//! Glyph outlines and clip boxes as pixel-space paths, rasterised to 8-bit coverage by zeno.

use ttf_parser::OutlineBuilder;
use zeno::{Command, Mask, Point, Scratch};

use super::Affine;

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

/// A path in pixel space, or a marker that its source had a non-finite coordinate (it then
/// covers nothing).
pub(super) struct Path {
    commands: Vec<Command>,
    finite: bool,
}

impl Path {
    /// False when a coordinate was not finite (the path then covers nothing).
    pub(super) fn is_finite(&self) -> bool {
        self.finite
    }

    /// The bytes its commands hold, spare capacity included: what dropping it overwrites.
    #[cfg(test)]
    pub(super) fn held_bytes(&self) -> usize {
        self.commands.capacity() * std::mem::size_of::<Command>()
    }

    /// The empty path: covers nothing.
    pub(super) fn empty() -> Self {
        Path {
            commands: Vec::new(),
            finite: true,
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
        b.finish()
    }

    /// Non-zero winding coverage over a `width` x `height` canvas, one byte per pixel.
    pub(super) fn coverage(&self, width: u32, height: u32, scratch: &mut Scratch) -> Vec<u8> {
        let mut mask = vec![0u8; width as usize * height as usize];
        if self.finite && !self.commands.is_empty() {
            Mask::with_scratch(&self.commands, scratch)
                .size(width, height)
                .render_into(&mut mask, None);
        }
        mask
    }
}

/// A glyph's outline is overwritten when the path goes: its shape tells which glyph, and so
/// which text, was drawn.
impl Drop for Path {
    fn drop(&mut self) {
        overwrite(&mut self.commands);
    }
}

/// Overwrites every slot of `commands`, spare capacity included, and leaves it empty. zeno's
/// `Command` has no `zeroize` support, and this crate cannot add it (neither the trait nor the
/// type is ours) nor write through a pointer (`forbid(unsafe_code)`). So this is a plain
/// overwrite that `black_box` keeps the compiler from dropping as dead stores: a best effort,
/// not `zeroize`'s volatile guarantee.
fn overwrite(commands: &mut Vec<Command>) {
    let capacity = commands.capacity();
    commands.clear();
    // Within capacity: no reallocation, so every slot of this allocation is written.
    commands.resize(capacity, Command::Close);
    std::hint::black_box(&mut *commands);
    #[cfg(test)]
    crate::atlas::count_wiped(capacity * std::mem::size_of::<Command>());
    commands.clear();
}

/// Collects a glyph outline (font units, from ttf-parser) into a pixel-space [`Path`].
pub(super) struct PathBuilder {
    transform: Affine,
    path: Path,
    /// The canvas plus [`MARGIN`]: x and y from -MARGIN to these.
    max: (f32, f32),
    /// Whether every point so far lies inside that box.
    inside: bool,
}

impl PathBuilder {
    /// A builder for a `width` x `height` canvas (at most `MAX_SIDE`).
    pub(super) fn new(transform: Affine, width: u32, height: u32) -> Self {
        PathBuilder {
            transform,
            path: Path::empty(),
            max: (width as f32 + MARGIN, height as f32 + MARGIN),
            inside: true,
        }
    }

    pub(super) fn finish(self) -> Path {
        let mut path = self.path;
        if !path.finite {
            overwrite(&mut path.commands);
        } else if !self.inside {
            let clipped = clip_to_box(&path.commands, self.max);
            let mut whole = std::mem::replace(&mut path.commands, clipped);
            overwrite(&mut whole);
        }
        path
    }

    fn point(&mut self, x: f32, y: f32) -> Point {
        let (px, py) = self.transform.apply(x, y);
        if !(px.is_finite() && py.is_finite()) {
            self.path.finite = false;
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

/// `commands` as closed polygons inside the box from (-MARGIN, -MARGIN) to `max`: curves
/// flattened, every contour clipped to the box.
fn clip_to_box(commands: &[Command], max: (f32, f32)) -> Vec<Command> {
    let mut out = Vec::new();
    let mut contour: Vec<P> = Vec::new();
    let mut current: P = (0.0, 0.0);
    let mut start: P = (0.0, 0.0);
    for command in commands {
        match *command {
            Command::MoveTo(p) => {
                flush(&mut contour, &mut out, max);
                current = wide(p);
                start = current;
                contour.push(current);
            }
            Command::LineTo(p) => {
                if contour.is_empty() {
                    contour.push(current);
                }
                current = wide(p);
                contour.push(current);
            }
            Command::QuadTo(c, p) => {
                if contour.is_empty() {
                    contour.push(current);
                }
                let (p0, c, p) = (current, wide(c), wide(p));
                let n = segments(&[p0, c, p]);
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    let u = 1.0 - t;
                    contour.push((
                        u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p.0,
                        u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p.1,
                    ));
                }
                current = p;
            }
            Command::CurveTo(c1, c2, p) => {
                if contour.is_empty() {
                    contour.push(current);
                }
                let (p0, c1, c2, p) = (current, wide(c1), wide(c2), wide(p));
                let n = segments(&[p0, c1, c2, p]);
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    contour.push((
                        a * p0.0 + b * c1.0 + c * c2.0 + d * p.0,
                        a * p0.1 + b * c1.1 + c * c2.1 + d * p.1,
                    ));
                }
                current = p;
            }
            Command::Close => {
                flush(&mut contour, &mut out, max);
                current = start;
            }
        }
    }
    flush(&mut contour, &mut out, max);
    out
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

/// Clips the closed polygon `contour` to the box from (-MARGIN, -MARGIN) to `max` and
/// appends it to `out`.
fn flush(contour: &mut Vec<P>, out: &mut Vec<Command>, max: (f32, f32)) {
    let lo = -f64::from(MARGIN);
    let (hx, hy) = (f64::from(max.0), f64::from(max.1));
    let mut poly = std::mem::take(contour);
    // Sutherland-Hodgman against each side of the box. The box is convex, so the winding
    // number of every point inside it is unchanged.
    poly = clip_side(&poly, |p| p.0 >= lo, |a, b| at_x(a, b, lo));
    poly = clip_side(&poly, |p| p.0 <= hx, |a, b| at_x(a, b, hx));
    poly = clip_side(&poly, |p| p.1 >= lo, |a, b| at_y(a, b, lo));
    poly = clip_side(&poly, |p| p.1 <= hy, |a, b| at_y(a, b, hy));
    if poly.len() >= 3 {
        // Intersections are on the box's edge up to rounding; clamp that away.
        let point = |p: P| {
            Point::new(
                (p.0 as f32).clamp(-MARGIN, max.0),
                (p.1 as f32).clamp(-MARGIN, max.1),
            )
        };
        out.push(Command::MoveTo(point(poly[0])));
        out.extend(poly[1..].iter().map(|&p| Command::LineTo(point(p))));
        out.push(Command::Close);
    }
}

fn clip_side(poly: &[P], inside: impl Fn(P) -> bool, cross: impl Fn(P, P) -> P) -> Vec<P> {
    let mut out = Vec::with_capacity(poly.len() + 4);
    let Some(&last) = poly.last() else {
        return out;
    };
    let mut prev = last;
    for &cur in poly {
        match (inside(prev), inside(cur)) {
            (true, true) => out.push(cur),
            (true, false) => out.push(cross(prev, cur)),
            (false, true) => {
                out.push(cross(prev, cur));
                out.push(cur);
            }
            (false, false) => {}
        }
        prev = cur;
    }
    out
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

impl OutlineBuilder for PathBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.path.commands.push(Command::MoveTo(p));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.path.commands.push(Command::LineTo(p));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let c = self.point(x1, y1);
        let p = self.point(x, y);
        self.path.commands.push(Command::QuadTo(c, p));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let c1 = self.point(x1, y1);
        let c2 = self.point(x2, y2);
        let p = self.point(x, y);
        self.path.commands.push(Command::CurveTo(c1, c2, p));
    }

    fn close(&mut self) {
        self.path.commands.push(Command::Close);
    }
}

#[cfg(test)]
mod tests;
