//! Glyph outlines and clip boxes as pixel-space paths, rasterised to 8-bit coverage by zeno.

use read_fonts::model::glyph::outline::PathSink;
use zeno::{Command, Mask, Origin, Point, Scratch, Transform};

use super::{Affine, MAX_OUTLINE_POINTS};
use crate::raster::outline::wipe_list;
use crate::wrap::{reserve_wiped, wipe_vec};

/// How far outside the canvas, in pixels, a point handed to zeno may lie.
///
/// A path with a point beyond the canvas plus this margin has its curves flattened and each
/// contour clipped to that box (Sutherland-Hodgman). The box is convex, so the non-zero
/// winding of every point inside it, and so the coverage of every pixel, is unchanged:
/// edges crossing the canvas are not moved. This is needed for two zeno limits:
/// - It converts points to 24.8 fixed point with an unchecked float-to-int cast (undefined
///   out of `i32` range) and multiplies edge deltas by 256 in `i32` (an overflow panic in
///   debug builds past about 2^23 / 256 px). Canvases are at most `MAX_SIDE` (1023) px, so
///   clipped points stay near 1 024 px and every product far below 2^31.
/// - Its line stepping divides by a truncated reciprocal (`0xFFFFFF / dx`), whose error grows
///   with an edge's length (about length / 65536 of a cell): a 4096 px edge loses about 6% of
///   the coverage of the cells it crosses. Clipped edges are at most the canvas diagonal.
///
/// Only the flattening of such a path's curves is approximate (see [`MAX_FLATTEN_SEGMENTS`]).
const MARGIN: f32 = 1.0;

/// The most line segments one curve is flattened into when its path leaves the canvas box.
/// Curves are split into sqrt(8 x control polygon length) segments, within about 0.03 px of
/// the curve for spans up to some 8 000 px; longer curves reach this cap and their chords may
/// stray further, which only happens with extreme transforms.
const MAX_FLATTEN_SEGMENTS: usize = 256;

/// The most points one path is flattened into when it leaves the canvas box: four times
/// [`MAX_OUTLINE_POINTS`], about 4 MiB of points in the flattening's lists. They are counted
/// before any list is made; a path past them is not usable (it covers nothing). Under a huge
/// transform every curve takes [`MAX_FLATTEN_SEGMENTS`] segments, so an outline within
/// [`MAX_OUTLINE_POINTS`] could otherwise be flattened into 8 Mi points, about 270 MB.
pub(crate) const MAX_FLATTEN_POINTS: usize = 262_144;

/// A path in pixel space, or a marker that its source could not be kept: a coordinate was
/// not finite, or it had more than [`MAX_OUTLINE_POINTS`] points (it then covers nothing).
pub(super) struct Path {
    commands: Vec<Command>,
    usable: bool,
    /// The points its flattening made: 0 for a path inside the canvas box.
    flattened: usize,
}

impl Path {
    /// False when a coordinate was not finite or the source had too many points (the path
    /// then covers nothing).
    pub(super) fn is_usable(&self) -> bool {
        self.usable
    }

    /// The points flattening the path made (0 when it lay inside the canvas box).
    pub(super) fn flattened(&self) -> usize {
        self.flattened
    }

    /// The empty path: covers nothing.
    pub(super) fn empty() -> Self {
        Path {
            commands: Vec::new(),
            usable: true,
            flattened: 0,
        }
    }

    /// The closed polygon through `points` (font units) under `transform`, for a `width` x
    /// `height` canvas.
    pub(super) fn polygon(
        points: &[(f32, f32)],
        transform: Affine,
        width: u32,
        height: u32,
    ) -> Self {
        let mut b = PathBuilder::new(transform, width, height);
        let mut points = points.iter();
        if let Some(&(x, y)) = points.next() {
            b.move_to(x, y);
        }
        for &(x, y) in points {
            b.line_to(x, y);
        }
        b.close();
        b.finish(MAX_FLATTEN_POINTS)
    }

    /// Non-zero winding coverage over a `width` x `height` canvas, one byte per pixel, its
    /// rows top first. `rows` says which way zeno walks the shape (see [`Rows`]).
    pub(super) fn coverage(
        &self,
        width: u32,
        height: u32,
        scratch: &mut Scratch,
        rows: Rows,
    ) -> Vec<u8> {
        let mut mask = vec![0u8; width as usize * height as usize];
        if self.usable && !self.commands.is_empty() {
            let mut render = Mask::with_scratch(&self.commands, scratch);
            render.size(width, height);
            if rows == Rows::BottomUp {
                // y' = height - y, exact for the values a canvas holds; zeno then writes
                // the rows of that y-up shape bottom first.
                let flip = Transform::new(1.0, 0.0, 0.0, -1.0, 0.0, height as f32);
                render.transform(Some(flip)).origin(Origin::BottomLeft);
            }
            render.render_into(&mut mask, None);
        }
        mask
    }
}

/// Which way zeno walks a path's shape. Its coverage is not symmetric under a flip: a shape
/// and its mirror image differ by a level or two at antialiased edges.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rows {
    /// The canvas's own y-down shape.
    TopDown,
    /// The shape flipped to y up, as swash rasterised a glyph's layers.
    BottomUp,
}

/// A glyph's outline is overwritten when the path goes: its shape tells which glyph, and so
/// which text, was drawn.
impl Drop for Path {
    fn drop(&mut self) {
        wipe_list(&mut self.commands, Command::Close);
    }
}

/// Collects a glyph outline (font units, from read-fonts) into a pixel-space [`Path`]. It
/// keeps at most [`MAX_OUTLINE_POINTS`] points and twice as many commands, the bound of the
/// grey outlines' pen: a `CFF` charstring has no point bound in read-fonts. Past either the
/// path is not usable, and nothing more is kept.
pub(super) struct PathBuilder {
    transform: Affine,
    path: Path,
    /// The canvas plus [`MARGIN`]: x and y from -MARGIN to these.
    max: (f32, f32),
    /// Whether every point so far lies inside that box.
    inside: bool,
    /// The points taken so far.
    points: usize,
}

impl PathBuilder {
    /// A builder for a `width` x `height` canvas (at most `MAX_SIDE`).
    pub(super) fn new(transform: Affine, width: u32, height: u32) -> Self {
        PathBuilder {
            transform,
            path: Path::empty(),
            max: (width as f32 + MARGIN, height as f32 + MARGIN),
            inside: true,
            points: 0,
        }
    }

    /// The path, flattened and clipped to the canvas box when it leaves it. Flattening it
    /// into more than `limit` points (counted first, before any list is made) leaves it not
    /// usable.
    pub(super) fn finish(self, limit: usize) -> Path {
        let mut path = self.path;
        if path.usable && !self.inside {
            let points = flattened_points(&path.commands, self.max, limit);
            if points <= limit {
                let clipped = clip_to_box(&path.commands, self.max);
                let mut whole = std::mem::replace(&mut path.commands, clipped);
                wipe_list(&mut whole, Command::Close);
                path.flattened = points;
            } else {
                path.usable = false;
            }
        }
        if !path.usable {
            wipe_list(&mut path.commands, Command::Close);
        }
        path
    }

    /// Whether a command with `points` more points fits the bounds; marks the path not
    /// usable when it does not.
    fn fits(&mut self, points: usize) -> bool {
        self.points += points;
        let fits = self.path.usable
            && self.points <= MAX_OUTLINE_POINTS
            && self.path.commands.len() < 2 * MAX_OUTLINE_POINTS;
        if !fits {
            self.path.usable = false;
        }
        fits
    }

    /// Adds `command` to the path's list, which wipes the block it leaves when it outgrows it.
    fn keep(&mut self, command: Command) {
        reserve_wiped(&mut self.path.commands, 1, Command::Close);
        self.path.commands.push(command);
    }

    fn point(&mut self, x: f32, y: f32) -> Point {
        let (px, py) = self.transform.apply(x, y);
        if !(px.is_finite() && py.is_finite()) {
            self.path.usable = false;
            return Point::new(0.0, 0.0);
        }
        if !(-MARGIN..=self.max.0).contains(&px) || !(-MARGIN..=self.max.1).contains(&py) {
            self.inside = false;
        }
        Point::new(px, py)
    }
}

type P = (f64, f64);

fn wide(p: Point) -> P {
    (f64::from(p.x), f64::from(p.y))
}

/// The lists a flattening works in. They hold the points of the outline being clipped, which
/// tell what text was drawn, so each is wiped when the flattening ends, and a list that
/// outgrows its room wipes the block it leaves ([`reserve_wiped`]).
#[derive(Default)]
struct Flattening {
    /// The contour being collected, its curves flattened.
    contour: Vec<P>,
    /// The two polygons the four sides of the box clip in turn, each from the one before.
    polygons: [Vec<P>; 2],
}

/// A point of no value, for the lists of [`P`] to be wiped with.
const NO_POINT: P = (0.0, 0.0);

impl Flattening {
    /// Adds `p` to the contour.
    fn keep(&mut self, p: P) {
        keep_point(&mut self.contour, p);
    }
}

impl Drop for Flattening {
    fn drop(&mut self) {
        for list in std::iter::once(&mut self.contour).chain(&mut self.polygons) {
            if list.capacity() > 0 {
                wipe_vec(list, NO_POINT);
            }
        }
    }
}

/// Adds `p` to `list`, which wipes the block it leaves when it outgrows it.
fn keep_point(list: &mut Vec<P>, p: P) {
    reserve_wiped(list, 1, NO_POINT);
    list.push(p);
}

/// `commands` as closed polygons inside the box from (-MARGIN, -MARGIN) to `max`: curves
/// flattened, every contour clipped to the box.
fn clip_to_box(commands: &[Command], max: (f32, f32)) -> Vec<Command> {
    let mut out = Vec::new();
    let mut work = Flattening::default();
    let mut current: P = (0.0, 0.0);
    let mut start: P = (0.0, 0.0);
    for command in commands {
        match *command {
            Command::MoveTo(p) => {
                flush(&mut work, &mut out, max);
                current = wide(p);
                start = current;
                work.keep(current);
            }
            Command::LineTo(p) => {
                if work.contour.is_empty() {
                    work.keep(current);
                }
                current = wide(p);
                work.keep(current);
            }
            Command::QuadTo(c, p) => {
                if work.contour.is_empty() {
                    work.keep(current);
                }
                let (p0, c, p) = (current, wide(c), wide(p));
                let n = curve_points(&[p0, c, p], max);
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    let u = 1.0 - t;
                    work.keep((
                        u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p.0,
                        u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p.1,
                    ));
                }
                current = p;
            }
            Command::CurveTo(c1, c2, p) => {
                if work.contour.is_empty() {
                    work.keep(current);
                }
                let (p0, c1, c2, p) = (current, wide(c1), wide(c2), wide(p));
                let n = curve_points(&[p0, c1, c2, p], max);
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    work.keep((
                        a * p0.0 + b * c1.0 + c * c2.0 + d * p.0,
                        a * p0.1 + b * c1.1 + c * c2.1 + d * p.1,
                    ));
                }
                current = p;
            }
            Command::Close => {
                flush(&mut work, &mut out, max);
                current = start;
            }
        }
    }
    flush(&mut work, &mut out, max);
    out
}

/// The points `clip_to_box` makes of `commands`, counted without making them; past `limit`
/// it stops counting and answers more than `limit`. Each contour also counts its first point
/// again after a close, so this is never less than what is made.
fn flattened_points(commands: &[Command], max: (f32, f32), limit: usize) -> usize {
    let mut points = 0usize;
    let mut current: P = (0.0, 0.0);
    let mut start: P = (0.0, 0.0);
    for command in commands {
        points = points.saturating_add(match *command {
            Command::MoveTo(p) => {
                current = wide(p);
                start = current;
                1
            }
            Command::LineTo(p) => {
                current = wide(p);
                1
            }
            Command::QuadTo(c, p) => {
                let n = curve_points(&[current, wide(c), wide(p)], max);
                current = wide(p);
                n
            }
            Command::CurveTo(c1, c2, p) => {
                let n = curve_points(&[current, wide(c1), wide(c2), wide(p)], max);
                current = wide(p);
                n
            }
            Command::Close => {
                current = start;
                1
            }
        });
        if points > limit {
            break;
        }
    }
    points
}

/// The points a curve with this control polygon is flattened into: 1 (its chord) when every
/// control point lies outside one side of the box from (-MARGIN, -MARGIN) to `max`. The curve
/// lies in its control points' hull, so it and its chord both lie outside that side, where
/// clipping to the box replaces either with the same stretch of the box's edge.
fn curve_points(polygon: &[P], max: (f32, f32)) -> usize {
    let lo = -f64::from(MARGIN);
    let (hx, hy) = (f64::from(max.0), f64::from(max.1));
    let outside = |side: fn(P, f64) -> bool, edge: f64| polygon.iter().all(|&p| side(p, edge));
    if outside(|p, e| p.0 < e, lo)
        || outside(|p, e| p.0 > e, hx)
        || outside(|p, e| p.1 < e, lo)
        || outside(|p, e| p.1 > e, hy)
    {
        return 1;
    }
    segments(polygon)
}

/// How many segments to flatten a curve with this control polygon into.
fn segments(polygon: &[P]) -> usize {
    let length: f64 = polygon
        .windows(2)
        .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
        .sum();
    let n = (8.0 * length).sqrt().ceil();
    if n.is_finite() {
        (n as usize).clamp(1, MAX_FLATTEN_SEGMENTS)
    } else {
        MAX_FLATTEN_SEGMENTS
    }
}

/// Clips the closed polygon the work's contour holds to the box from (-MARGIN, -MARGIN) to
/// `max` and appends it to `out`, then empties the contour (its points stay in its block until
/// the flattening ends).
fn flush(work: &mut Flattening, out: &mut Vec<Command>, max: (f32, f32)) {
    let lo = -f64::from(MARGIN);
    let (hx, hy) = (f64::from(max.0), f64::from(max.1));
    let Flattening {
        contour,
        polygons: [a, b],
    } = work;
    #[cfg(test)]
    FLATTENED.with(|n| n.set(n.get() + contour.len()));
    // Sutherland-Hodgman against each side of the box, the result of one into the list the next
    // reads. The box is convex, so the winding number of every point inside it is unchanged.
    clip_side(contour, a, |p| p.0 >= lo, |p, q| at_x(p, q, lo));
    clip_side(a, b, |p| p.0 <= hx, |p, q| at_x(p, q, hx));
    clip_side(b, a, |p| p.1 >= lo, |p, q| at_y(p, q, lo));
    clip_side(a, b, |p| p.1 <= hy, |p, q| at_y(p, q, hy));
    if b.len() >= 3 {
        // Intersections are on the box's edge up to rounding; clamp that away.
        let point = |p: P| {
            Point::new(
                (p.0 as f32).clamp(-MARGIN, max.0),
                (p.1 as f32).clamp(-MARGIN, max.1),
            )
        };
        reserve_wiped(out, b.len() + 1, Command::Close);
        out.push(Command::MoveTo(point(b[0])));
        out.extend(b[1..].iter().map(|&p| Command::LineTo(point(p))));
        out.push(Command::Close);
    }
    contour.clear();
}

/// Clips the closed polygon `poly` to one side of the box: `out` is emptied and takes the part
/// of `poly` that is `inside`, with each edge that crosses `cross`ed at the side.
fn clip_side(poly: &[P], out: &mut Vec<P>, inside: impl Fn(P) -> bool, cross: impl Fn(P, P) -> P) {
    out.clear();
    reserve_wiped(out, poly.len() + 4, NO_POINT);
    let Some(&last) = poly.last() else {
        return;
    };
    let mut prev = last;
    for &cur in poly {
        match (inside(prev), inside(cur)) {
            (true, true) => keep_point(out, cur),
            (true, false) => keep_point(out, cross(prev, cur)),
            (false, true) => {
                keep_point(out, cross(prev, cur));
                keep_point(out, cur);
            }
            (false, false) => {}
        }
        prev = cur;
    }
}

/// The point on segment `ab` at x = `x` (a and b are on opposite sides of it).
fn at_x(a: P, b: P, x: f64) -> P {
    let t = (x - a.0) / (b.0 - a.0);
    (x, a.1 + t * (b.1 - a.1))
}

/// The point on segment `ab` at y = `y`.
fn at_y(a: P, b: P, y: f64) -> P {
    let t = (y - a.1) / (b.1 - a.1);
    (a.0 + t * (b.0 - a.0), y)
}

impl PathSink for PathBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        if self.fits(1) {
            let p = self.point(x, y);
            self.keep(Command::MoveTo(p));
        }
    }

    fn line_to(&mut self, x: f32, y: f32) {
        if self.fits(1) {
            let p = self.point(x, y);
            self.keep(Command::LineTo(p));
        }
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        if self.fits(2) {
            let c = self.point(cx0, cy0);
            let p = self.point(x, y);
            self.keep(Command::QuadTo(c, p));
        }
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        if self.fits(3) {
            let c1 = self.point(cx0, cy0);
            let c2 = self.point(cx1, cy1);
            let p = self.point(x, y);
            self.keep(Command::CurveTo(c1, c2, p));
        }
    }

    fn close(&mut self) {
        if self.fits(0) {
            self.keep(Command::Close);
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many points this thread's flattening made.
    static FLATTENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The points this thread's flattening made, for tests that check nothing past a bound was
/// made.
#[cfg(test)]
pub(super) fn flattened_so_far() -> usize {
    FLATTENED.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests;
