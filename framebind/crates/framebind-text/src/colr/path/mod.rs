//! Glyph outlines and clip boxes as paths in pixel space.

use read_fonts::model::glyph::outline::PathSink;
use zeno::{Command, Fill, Point, Transform, Vector};

use super::area::Area;
use super::{Affine, MAX_OUTLINE_POINTS};
use crate::raster::fill::{FillGrid, FirstRow, Placed};
use crate::raster::outline::wipe_list;
use crate::raster::wiped::WipedBytes;
use crate::raster::work::Work;
use crate::wrap::{reserve_wiped, wipe_vec};

/// How far outside the canvas a point may lie, in px.
///
/// A path that leaves this box has its curves flattened and each contour clipped to it
/// (Sutherland-Hodgman). The box is convex, so the winding inside it does not change. The fill
/// needs this for two reasons:
/// - It moves points further out than `MAX_FILL_SIDE_PX` inwards.
/// - It divides by a truncated reciprocal, whose error grows with an edge's length. A 4096 px edge
///   loses about 6% of the coverage of the cells it crosses.
const MARGIN: f32 = 1.0;

/// Most segments a curve is flattened into. The usual count is sqrt(8 x control polygon length),
/// within about 0.03 px of the curve for spans up to some 8,000 px. Longer curves are less exact.
const MAX_FLATTEN_SEGMENTS: usize = 256;

/// Most points a path is flattened into, about 4 MiB. They are counted first, and a path with more
/// covers nothing. Under a huge transform an outline of [`MAX_OUTLINE_POINTS`] would otherwise take
/// about 270 MB.
pub(crate) const MAX_FLATTEN_POINTS: usize = 262_144;

pub(super) struct Path {
    commands: Commands,
    usable: bool,
    /// 0 for a path inside the canvas box.
    flattened: usize,
    /// The box of its points, control points included. `min` is above `max` for an empty path.
    min: (f32, f32),
    max: (f32, f32),
}

impl Path {
    /// False when a coordinate was not finite or there were too many points. The path then covers
    /// nothing.
    pub(super) fn is_usable(&self) -> bool {
        self.usable
    }

    /// Hands the list on for the next path.
    pub(super) fn into_commands(self) -> Commands {
        self.commands
    }

    pub(super) fn flattened(&self) -> usize {
        self.flattened
    }

    pub(super) fn empty() -> Self {
        Path {
            commands: Commands::default(),
            usable: true,
            flattened: 0,
            min: (f32::INFINITY, f32::INFINITY),
            max: (f32::NEG_INFINITY, f32::NEG_INFINITY),
        }
    }

    /// The pixels the path can cover. Clipping points about 10^18 px away loses precision and can
    /// put ink outside this box, where it is cut off.
    pub(super) fn area(&self) -> Area {
        if !self.usable {
            return Area::EMPTY;
        }
        // The cast saturates, so nothing is left of 0 or above it.
        let across = |min: f32, max: f32| min.floor() as u32..max.ceil() as u32;
        Area::new(
            across(self.min.0, self.max.0),
            across(self.min.1, self.max.1),
        )
    }

    /// The closed polygon through `points`, in font units.
    pub(super) fn polygon(points: &[(f32, f32)], mut b: PathBuilder) -> Self {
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

    /// Fills `mask`, all zeros, with the path's coverage over `area` of a canvas of `canvas_height`
    /// rows, the top row first. `None` when `work` cannot pay for the fill. The part that was
    /// filled is wiped then.
    pub(super) fn coverage(
        &self,
        area: Area,
        mut mask: WipedBytes,
        canvas_height: u32,
        grid: &mut FillGrid,
        rows: Rows,
        work: &Work,
    ) -> Option<WipedBytes> {
        if self.usable && !self.commands.0.is_empty() {
            let (flip, first_row, lowest) = match rows {
                Rows::TopDown => (None, FirstRow::Lowest, area.rows().start),
                // y' = height - y, exact for the values a canvas holds. The rows of the flipped
                // shape are written highest first.
                Rows::BottomUp => {
                    let flip = Transform::new(1.0, 0.0, 0.0, -1.0, 0.0, canvas_height as f32);
                    let lowest = canvas_height - area.rows().end;
                    (Some(flip), FirstRow::Highest, lowest)
                }
            };
            let placed = Placed {
                width: area.width(),
                height: area.height(),
                shift: Vector::ZERO,
                first_row,
                // The budget pays for a fill by its edges, not for a sweep of every pixel.
                is_dense: false,
            };
            let origin = (area.columns().start, lowest);
            let is_filled = grid.fill_within(work, placed, origin, &mut mask, |edges| {
                zeno::apply(&self.commands.0, Fill::NonZero, flip, edges);
            });
            if !is_filled {
                return None;
            }
        }
        Some(mask)
    }
}

/// The direction in which a path's rows are walked. A shape and its mirror image differ by a level
/// or two at antialiased edges.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rows {
    /// The canvas's own y-down shape.
    TopDown,
    /// The shape flipped to y up.
    BottomUp,
}

/// The commands of a path. Wiped on drop, because a glyph's shape tells what text was drawn. The
/// paths of a glyph share one list, which is wiped once.
#[derive(Default)]
pub(super) struct Commands(Vec<Command>);

#[cfg(test)]
impl Commands {
    /// Spare room included.
    pub(super) fn room_bytes(&self) -> usize {
        self.0.capacity() * size_of::<Command>()
    }
}

impl Drop for Commands {
    fn drop(&mut self) {
        wipe_list(&mut self.0, Command::Close);
    }
}

/// Collects a glyph outline into a pixel-space [`Path`]. With more than [`MAX_OUTLINE_POINTS`]
/// points, or twice as many commands, the path is not usable.
pub(super) struct PathBuilder {
    transform: Affine,
    path: Path,
    /// The right and bottom of the canvas plus [`MARGIN`].
    max: (f32, f32),
    points: usize,
}

impl PathBuilder {
    /// For a `width` x `height` canvas of at most `MAX_SIDE`.
    pub(super) fn new(transform: Affine, width: u32, height: u32) -> Self {
        PathBuilder {
            transform,
            path: Path::empty(),
            max: (width as f32 + MARGIN, height as f32 + MARGIN),
            points: 0,
        }
    }

    pub(super) fn with_room(mut self, mut commands: Commands) -> Self {
        commands.0.clear();
        self.path.commands = commands;
        self
    }

    /// Returns the path, flattened and clipped when it leaves the canvas box. It is not usable when
    /// flattening would make more than `limit` points.
    pub(super) fn finish(self, limit: usize) -> Path {
        let mut path = self.path;
        let (low, high) = (path.min.0.min(path.min.1), self.max);
        let inside = low >= -MARGIN && path.max.0 <= high.0 && path.max.1 <= high.1;
        if path.usable && !inside {
            let points = flattened_points(&path.commands.0, self.max, limit);
            if points <= limit {
                path.commands = Commands(clip_to_box(&path.commands.0, self.max));
                path.flattened = points;
                // What is left lies in both boxes.
                path.min = (path.min.0.max(-MARGIN), path.min.1.max(-MARGIN));
                path.max = (path.max.0.min(high.0), path.max.1.min(high.1));
            } else {
                path.usable = false;
            }
        }
        if !path.usable {
            // Not wiped here: the block is wiped once, when the glyph is drawn.
            path.commands.0.clear();
        }
        path
    }

    /// Whether a command with `points` more points fits. Marks the path not usable when it does
    /// not.
    fn fits(&mut self, points: usize) -> bool {
        self.points += points;
        let fits = self.path.usable
            && self.points <= MAX_OUTLINE_POINTS
            && self.path.commands.0.len() < 2 * MAX_OUTLINE_POINTS;
        if !fits {
            self.path.usable = false;
        }
        fits
    }

    /// Adds `command`. A block that is outgrown is wiped.
    fn keep(&mut self, command: Command) {
        let commands = &mut self.path.commands.0;
        if commands.len() == commands.capacity() {
            reserve_wiped(commands, 1, Command::Close);
        }
        commands.push(command);
    }

    fn point(&mut self, x: f32, y: f32) -> Point {
        let (px, py) = self.transform.apply(x, y);
        if !(px.is_finite() && py.is_finite()) {
            self.path.usable = false;
            return Point::new(0.0, 0.0);
        }
        let Path { min, max, .. } = &mut self.path;
        *min = (min.0.min(px), min.1.min(py));
        *max = (max.0.max(px), max.1.max(py));
        Point::new(px, py)
    }
}

type P = (f64, f64);

fn wide(p: Point) -> P {
    (f64::from(p.x), f64::from(p.y))
}

/// The lists a flattening works in. They hold points of the outline, so they are wiped, also when
/// they outgrow their block ([`reserve_wiped`]).
#[derive(Default)]
struct Flattening {
    /// The contour being collected, its curves flattened.
    contour: Vec<P>,
    /// The four sides of the box clip from one into the other in turn.
    polygons: [Vec<P>; 2],
}

const NO_POINT: P = (0.0, 0.0);

impl Flattening {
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

fn keep_point(list: &mut Vec<P>, p: P) {
    reserve_wiped(list, 1, NO_POINT);
    list.push(p);
}

/// `commands` as closed polygons, flattened and clipped to the box from (-MARGIN, -MARGIN) to
/// `max`.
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

/// How many points `clip_to_box` makes of `commands`, never too few. Stops counting past `limit`.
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

/// The points to flatten a curve into. 1 when every control point lies outside one side of the box:
/// the curve and its chord both do then, and clipping replaces either with the same stretch of the
/// box's edge.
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

/// Clips the collected contour to the box, appends it to `out` and empties it.
fn flush(work: &mut Flattening, out: &mut Vec<Command>, max: (f32, f32)) {
    let lo = -f64::from(MARGIN);
    let (hx, hy) = (f64::from(max.0), f64::from(max.1));
    let Flattening {
        contour,
        polygons: [a, b],
    } = work;
    #[cfg(test)]
    FLATTENED.with(|n| n.set(n.get() + contour.len()));
    // Sutherland-Hodgman against each side of the box, from one list into the other.
    clip_side(contour, a, |p| p.0 >= lo, |p, q| at_x(p, q, lo));
    clip_side(a, b, |p| p.0 <= hx, |p, q| at_x(p, q, hx));
    clip_side(b, a, |p| p.1 >= lo, |p, q| at_y(p, q, lo));
    clip_side(a, b, |p| p.1 <= hy, |p, q| at_y(p, q, hy));
    if b.len() >= 3 {
        // Intersections are on the box's edge up to rounding.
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

/// Clips the closed polygon `poly` to one side of the box. Edges that pass the side are cut by
/// `cross`.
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

/// The point on segment `ab` at x = `x`. `a` and `b` must be on opposite sides of it.
fn at_x(a: P, b: P, x: f64) -> P {
    let t = (x - a.0) / (b.0 - a.0);
    (x, a.1 + t * (b.1 - a.1))
}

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
    static FLATTENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn flattened_so_far() -> usize {
    FLATTENED.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests;
