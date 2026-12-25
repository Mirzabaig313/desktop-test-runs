//! COLRv1 gradients (OpenType `COLR` §"Color lines", §"Linear gradients", §"Radial
//! gradients", §"Sweep gradients"), evaluated at a point in the paint's font space.
//!
//! read-fonts hands a gradient over as a [`Brush`]: its stops sorted and normalised to 0..1,
//! with the geometry moved to match; a linear gradient as the two points its color line runs
//! between (the table's third point already applied); a sweep in clockwise degrees. The
//! sweep is turned back to the table's counter-clockwise degrees here.
//!
//! Colors are interpolated premultiplied in sRGB. The spec (CPAL §"Interpolation of colors")
//! asks for linear-light values; like browsers and Skia for COLRv1, we stay in sRGB so the
//! result matches what the same emoji looks like elsewhere, and so compositing (also sRGB,
//! see `composite`) sees the same values.

use read_fonts::model::glyph::color::{Brush, ColorStop, Extend};

use super::Affine;
use super::canvas::Pixel;

/// At most this many stops are read from one color line (its count is a `u16`).
pub(super) const MAX_STOPS: usize = u16::MAX as usize;

/// The stops and extend mode of a gradient brush; `None` for a solid. An extend mode the format
/// does not define is pad, as the `COLR` chapter asks ("applications should use EXTEND_PAD by
/// default").
pub(super) fn stops_of<'b>(brush: &Brush<'b>) -> Option<(&'b [ColorStop], Extend)> {
    let (stops, extend) = match *brush {
        Brush::Solid { .. } => return None,
        Brush::LinearGradient {
            color_stops,
            extend,
            ..
        }
        | Brush::RadialGradient {
            color_stops,
            extend,
            ..
        }
        | Brush::SweepGradient {
            color_stops,
            extend,
            ..
        } => (color_stops, extend),
    };
    let extend = if extend == Extend::Unknown {
        Extend::Pad
    } else {
        extend
    };
    Some((stops, extend))
}

#[derive(Clone, Copy, Debug)]
struct Stop {
    offset: f32,
    color: Pixel,
}

/// The stops of a gradient, sorted by offset, with its extend mode.
pub(crate) struct ColorLine {
    stops: Vec<Stop>,
    extend: Extend,
    /// False when a stop offset is not finite: nothing is drawn.
    finite: bool,
}

impl ColorLine {
    /// Stops as (offset, premultiplied color), their alpha already including the stop's own
    /// alpha.
    pub(crate) fn new(stops: impl IntoIterator<Item = (f32, Pixel)>, extend: Extend) -> Self {
        let mut finite = true;
        let mut sorted: Vec<Stop> = stops
            .into_iter()
            .take(MAX_STOPS)
            .map(|(offset, color)| {
                finite &= offset.is_finite();
                Stop { offset, color }
            })
            .collect();
        // Stable, so stops at the same offset keep their font order (§"Color lines": the
        // first applies below the offset, the last at and above it).
        sorted.sort_by(|a, b| a.offset.total_cmp(&b.offset));
        ColorLine {
            stops: sorted,
            extend,
            finite,
        }
    }

    fn first(&self) -> f32 {
        self.stops.first().map_or(0.0, |s| s.offset)
    }

    fn last(&self) -> f32 {
        self.stops.last().map_or(0.0, |s| s.offset)
    }

    /// Whether this line paints anything: it needs a stop, finite offsets, and (with repeat
    /// or reflect) two distinct offsets, or the line is ill-formed (§"Color lines").
    fn is_drawable(&self) -> bool {
        match self.stops.len() {
            0 => false,
            1 => self.finite,
            _ => self.finite && (self.extend == Extend::Pad || self.last() - self.first() > 0.0),
        }
    }

    /// `t` with the extend mode applied to the interval from the first to the last stop (which
    /// need not be 0 and 1); NaN where there is none.
    fn extended(&self, t: f32) -> f32 {
        let (first, last) = (self.first(), self.last());
        let range = last - first;
        match self.extend {
            Extend::Repeat if range > 0.0 => {
                let u = (t - first) / range;
                first + (u - u.floor()) * range
            }
            Extend::Reflect if range > 0.0 => {
                let m = ((t - first) / range).rem_euclid(2.0);
                let m = if m > 1.0 { 2.0 - m } else { m };
                first + m * range
            }
            _ => t,
        }
    }

    /// Whether `t` lies between the stop `above` and the one below it.
    fn is_between(&self, t: f32, above: usize) -> bool {
        above > 0 && self.stops[above - 1].offset <= t && t < self.stops[above].offset
    }

    /// The color at `t`, which is extended already; `None` for a NaN. `above` is the stop above the
    /// last point asked for, where the search starts: the next pixel mostly lies between the same
    /// two stops.
    fn at(&self, t: f32, above: &mut usize) -> Option<Pixel> {
        let (lo, hi) = (self.stops.first()?, self.stops.last()?);
        if t.is_nan() {
            return None;
        }
        if t < lo.offset {
            return Some(lo.color);
        }
        if t >= hi.offset {
            return Some(hi.color);
        }
        // The last stop at or below t, and the first one above it.
        if !self.is_between(t, *above) {
            *above = self.stops.partition_point(|s| s.offset <= t);
        }
        let (a, b) = (self.stops[*above - 1], self.stops[*above]);
        let f = (t - a.offset) / (b.offset - a.offset);
        Some(std::array::from_fn(|c| {
            a.color[c] + (b.color[c] - a.color[c]) * f
        }))
    }
}

/// Where a gradient sits on the design grid, in the font units of the paint.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Geometry {
    /// Stop 0 at `p0`, stop 1 at `p1`; colors are constant at right angles to `p0p1`.
    Linear { p0: (f32, f32), p1: (f32, f32) },
    /// The circles of stop 0 (`c0`, `r0`) and stop 1 (`c1`, `r1`).
    Radial {
        c0: (f32, f32),
        r0: f32,
        c1: (f32, f32),
        r1: f32,
    },
    /// Stop 0 at `start` and stop 1 at `end`, in counter-clockwise degrees from +x. With
    /// equal angles (pad only) the last stop applies below the angle and the first at and
    /// above it: read-fonts hands such a sweep over with its stops reversed.
    Sweep {
        center: (f32, f32),
        start: f32,
        end: f32,
    },
}

pub(crate) struct Gradient {
    pub(crate) geometry: Geometry,
    pub(crate) line: ColorLine,
}

impl Gradient {
    /// The gradient of `brush` with `stops`, its stops' offsets and resolved colors; `None` for
    /// a solid.
    pub(super) fn from_brush(
        brush: &Brush<'_>,
        stops: Vec<(f32, Pixel)>,
        extend: Extend,
    ) -> Option<Gradient> {
        let point = |p: read_fonts::types::Point<f32>| (p.x, p.y);
        let geometry = match *brush {
            Brush::Solid { .. } => return None,
            Brush::LinearGradient { p0, p1, .. } => Geometry::Linear {
                p0: point(p0),
                p1: point(p1),
            },
            Brush::RadialGradient { c0, r0, c1, r1, .. } => Geometry::Radial {
                c0: point(c0),
                r0,
                c1: point(c1),
                r1,
            },
            // read-fonts' clockwise angles: 360 minus the counter-clockwise ones.
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                ..
            } => Geometry::Sweep {
                center: point(c0),
                start: 360.0 - start_angle,
                end: 360.0 - end_angle,
            },
        };
        Some(Gradient {
            geometry,
            line: ColorLine::new(stops, extend),
        })
    }

    /// Whether every number of the geometry and every stop offset is finite.
    pub(super) fn is_finite(&self) -> bool {
        let values: &[f32] = match &self.geometry {
            Geometry::Linear { p0, p1 } => &[p0.0, p0.1, p1.0, p1.1],
            Geometry::Radial { c0, r0, c1, r1 } => &[c0.0, c0.1, *r0, c1.0, c1.1, *r1],
            Geometry::Sweep { center, start, end } => &[center.0, center.1, *start, *end],
        };
        self.line.finite && finite(values)
    }

    /// The gradient ready to evaluate on the canvas, whose pixels `to_font` maps to the gradient's
    /// space, or `None` when it is ill-formed or degenerate and nothing is drawn.
    pub(super) fn shader(&self, to_font: Affine) -> Option<Shader<'_>> {
        if !self.line.is_drawable() {
            return None;
        }
        let kind = match self.geometry {
            Geometry::Linear { p0, p1 } => linear(p0, p1)?,
            Geometry::Radial { c0, r0, c1, r1 } => radial(c0, r0, c1, r1)?,
            Geometry::Sweep { center, start, end } => sweep(center, start, end, self.line.extend)?,
        };
        Some(Shader {
            kind,
            line: &self.line,
            to_font,
            above: 0,
        })
    }
}

enum Kind {
    /// t = (p - p0) · v / |v|², with `v` already divided by |v|².
    Linear {
        p0: (f64, f64),
        v: (f64, f64),
    },
    Radial(Circles),
    Sweep {
        center: (f64, f64),
        start: f64,
        /// `None` when start = end (pad only: the last stop below, the first at and above).
        inv_span: Option<f64>,
    },
}

pub(super) struct Shader<'g> {
    kind: Kind,
    line: &'g ColorLine,
    to_font: Affine,
    /// Where the last pixel lay among the stops (see [`ColorLine::at`]).
    above: usize,
}

/// The pixels [`Shader::places`] finds the places of at once.
pub(super) const BESIDE: usize = 8;

impl Shader<'_> {
    /// What it costs for each pixel, in the measure of [`super::px_work`]: finding where the pixel
    /// lies along the color line, then between which stops, by halves.
    pub(super) fn px_work(&self) -> u64 {
        /// Halving the stops once more than three stops take.
        const HALVE: u64 = 7;
        let place = match self.kind {
            Kind::Linear { .. } => 19,
            Kind::Radial(_) => 35,
            Kind::Sweep { .. } => 52,
        };
        let halvings = u64::from(self.line.stops.len().ilog2());
        place + HALVE * halvings.saturating_sub(1)
    }
}

impl Shader<'_> {
    /// Whether [`Shader::places`] takes less than the places one by one. A sweep's angles are worked
    /// out one by one either way.
    pub(super) fn has_places(&self) -> bool {
        !matches!(self.kind, Kind::Sweep { .. })
    }

    /// Where the centre of the pixel in column `x` of row `y` lies along the color line; NaN where
    /// nothing is painted.
    #[inline]
    pub(super) fn place(&self, x: u32, y: u32) -> f32 {
        let (x, y) = self.to_font.apply(x as f32 + 0.5, y as f32 + 0.5);
        self.kind.place(f64::from(x), f64::from(y)) as f32
    }

    /// [`Shader::place`] of the pixel and the ones right of it. `None` when nothing is painted on any
    /// of them, as on most of what lies outside a radial gradient's cone.
    pub(super) fn places(&self, x: u32, y: u32) -> Option<[f32; BESIDE]> {
        let y = y as f32 + 0.5;
        let points: [(f32, f32); BESIDE] =
            std::array::from_fn(|i| self.to_font.apply((x + i as u32) as f32 + 0.5, y));
        let (xs, ys) = (
            points.map(|p| f64::from(p.0)),
            points.map(|p| f64::from(p.1)),
        );
        // The kind is looked at once, and what is left has no branch, so the compiler works on
        // several pixels side by side.
        let places: [f64; BESIDE] = match self.kind {
            Kind::Linear { p0, v } => std::array::from_fn(|i| linear_t((xs[i], ys[i]), p0, v)),
            Kind::Radial(circles) if circles.is_quadratic() => circles.quadratic_ts(xs, ys)?,
            Kind::Radial(_) | Kind::Sweep { .. } => {
                std::array::from_fn(|i| self.kind.place(xs[i], ys[i]))
            }
        };
        Some(places.map(|t| t as f32))
    }

    /// The premultiplied colors at `places`, when all of them lie between the same two stops.
    pub(super) fn colors(&mut self, places: &[f32; BESIDE]) -> Option<[Pixel; BESIDE]> {
        if self.line.extend != Extend::Pad {
            return None;
        }
        // Finds the two stops around the first, for the pixel by itself too if the others do not
        // lie there.
        self.line.at(places[0], &mut self.above)?;
        let (line, above) = (self.line, self.above);
        if places.map(|t| line.is_between(t, above)) != [true; BESIDE] {
            return None;
        }
        let (a, b) = (line.stops[above - 1], line.stops[above]);
        let change: Pixel = std::array::from_fn(|c| b.color[c] - a.color[c]);
        let shares = places.map(|t| (t - a.offset) / (b.offset - a.offset));
        Some(shares.map(|share| std::array::from_fn(|c| a.color[c] + change[c] * share)))
    }

    /// The premultiplied color at the place `t` along the color line, `None` where nothing is
    /// painted.
    #[inline]
    pub(super) fn color(&mut self, t: f32) -> Option<Pixel> {
        self.line.at(self.line.extended(t), &mut self.above)
    }
}

impl Kind {
    /// Where the font-space point `(x, y)` lies along the color line; NaN where nothing is painted.
    #[inline]
    fn place(&self, x: f64, y: f64) -> f64 {
        match *self {
            Kind::Linear { p0, v } => linear_t((x, y), p0, v),
            Kind::Radial(circles) if circles.is_quadratic() => circles.quadratic_t(x, y),
            Kind::Radial(circles) => circles.linear_t(x, y),
            Kind::Sweep {
                center,
                start,
                inv_span,
            } => {
                let mut angle = (y - center.1).atan2(x - center.0).to_degrees();
                if angle < 0.0 {
                    angle += 360.0;
                }
                // Angles at or above 360° are not sampled (§"Sweep gradients").
                if angle >= 360.0 {
                    angle = 0.0;
                }
                match inv_span {
                    Some(inv) => (angle - start) * inv,
                    None if angle < start => f64::INFINITY,
                    None => f64::NEG_INFINITY,
                }
            }
        }
    }
}

fn finite(values: &[f32]) -> bool {
    values.iter().all(|v| v.is_finite())
}

fn wide((x, y): (f32, f32)) -> (f64, f64) {
    (f64::from(x), f64::from(y))
}

/// §"Linear gradients", as read-fonts hands them over: t runs from 0 at `p0` to 1 at `p1`,
/// constant at right angles to `p0p1`. Not drawn when the two points coincide.
fn linear(p0: (f32, f32), p1: (f32, f32)) -> Option<Kind> {
    if !finite(&[p0.0, p0.1, p1.0, p1.1]) {
        return None;
    }
    let (p0, p1) = (wide(p0), wide(p1));
    let v = (p1.0 - p0.0, p1.1 - p0.1);
    let len2v = v.0 * v.0 + v.1 * v.1;
    if !(len2v.is_finite() && len2v > 0.0) {
        return None;
    }
    Some(Kind::Linear {
        p0,
        v: (v.0 / len2v, v.1 / len2v),
    })
}

/// §"Radial gradients": the two-circle (two-point conical) gradient of the HTML canvas. Not
/// drawn when the circles are equal or both radii are zero.
fn radial(c0: (f32, f32), r0: f32, c1: (f32, f32), r1: f32) -> Option<Kind> {
    if !finite(&[c0.0, c0.1, r0, c1.0, c1.1, r1]) {
        return None;
    }
    if (c0 == c1 && r0 == r1) || (r0 == 0.0 && r1 == 0.0) {
        return None;
    }
    let (c0, c1) = (wide(c0), wide(c1));
    let (r0, r1) = (f64::from(r0), f64::from(r1));
    let cd = (c1.0 - c0.0, c1.1 - c0.1);
    let dr = r1 - r0;
    let cd2 = cd.0 * cd.0 + cd.1 * cd.1;
    let a = cd2 - dr * dr;
    if !a.is_finite() {
        return None;
    }
    Some(Kind::Radial(Circles {
        c0,
        cd,
        r0,
        dr,
        a,
        a_eps: 1e-9 * (cd2 + dr * dr),
    }))
}

/// The two circles of a radial gradient: c(t) = c0 + t·cd with the radius r(t) = r0 + t·dr.
///
/// A point's place is the largest t whose circle it lies on with r(t) >= 0, and NaN when there is
/// none (outside the cone). The boundary r(t) = 0 counts as painted: the apex of the cone (a
/// zero-radius circle) is a point. With `pd` the point relative to c0, |pd - t·cd|² = r(t)² gives
/// a·t² - 2b·t + c = 0 with a = |cd|² - dr², b = pd·cd + r0·dr, c = |pd|² - r0².
#[derive(Clone, Copy)]
struct Circles {
    c0: (f64, f64),
    cd: (f64, f64),
    r0: f64,
    dr: f64,
    /// |cd|² - dr², the quadratic's leading coefficient.
    a: f64,
    /// Below this |a| the quadratic is treated as linear.
    a_eps: f64,
}

impl Circles {
    /// Whether the equation is quadratic. It is linear when one circle touches the other from
    /// inside.
    fn is_quadratic(self) -> bool {
        self.a.abs() > self.a_eps
    }

    /// The equation's b and c for the font-space point `(x, y)`.
    #[inline]
    fn terms(self, x: f64, y: f64) -> (f64, f64) {
        let pd = (x - self.c0.0, y - self.c0.1);
        let b = pd.0 * self.cd.0 + pd.1 * self.cd.1 + self.r0 * self.dr;
        let c = pd.0 * pd.0 + pd.1 * pd.1 - self.r0 * self.r0;
        (b, c)
    }

    #[inline]
    fn has_radius(self, t: f64) -> bool {
        self.r0 + t * self.dr >= 0.0
    }

    /// `t` where its circle has a radius, else `otherwise`.
    #[inline]
    fn with_radius(self, t: f64, otherwise: f64) -> f64 {
        if self.has_radius(t) { t } else { otherwise }
    }

    fn linear_t(self, x: f64, y: f64) -> f64 {
        let (b, c) = self.terms(x, y);
        if b == 0.0 {
            return f64::NAN;
        }
        self.with_radius(c / (2.0 * b), f64::NAN)
    }

    /// The quadratic's b for the font-space point `(x, y)`, and the square its solutions take the
    /// root of: below 0, or NaN, when the point lies on no circle.
    #[inline]
    fn squared(self, x: f64, y: f64) -> (f64, f64) {
        let (b, c) = self.terms(x, y);
        (b, b * b - self.a * c)
    }

    /// The larger of the quadratic's two solutions, of the root `s`: the point's place where its
    /// circle has a radius, which in most gradients is everywhere.
    #[inline]
    fn farther_t(self, b: f64, s: f64) -> f64 {
        (if self.a > 0.0 { b + s } else { b - s }) / self.a
    }

    /// The smaller one: the place where the larger has no radius and this one does.
    #[inline]
    fn nearer_t(self, b: f64, s: f64) -> f64 {
        (if self.a > 0.0 { b - s } else { b + s }) / self.a
    }

    #[inline]
    fn quadratic_t(self, x: f64, y: f64) -> f64 {
        let (b, square) = self.squared(x, y);
        if square.is_nan() || square < 0.0 {
            return f64::NAN;
        }
        let s = square.sqrt();
        let farther = self.farther_t(b, s);
        if self.has_radius(farther) {
            return farther;
        }
        self.with_radius(self.nearer_t(b, s), f64::NAN)
    }

    /// [`Circles::quadratic_t`] of points side by side. Each step is done for all of them or for
    /// none, so most of the points outside a cone cost no root and no division: `None` when all of
    /// them lie on no circle.
    fn quadratic_ts(self, xs: [f64; BESIDE], ys: [f64; BESIDE]) -> Option<[f64; BESIDE]> {
        let terms: [_; BESIDE] = std::array::from_fn(|i| self.squared(xs[i], ys[i]));
        let (bs, squares) = (terms.map(|t| t.0), terms.map(|t| t.1));
        if squares.map(|square| square >= 0.0) == [false; BESIDE] {
            return None;
        }
        // The root of a number below 0 is NaN, and so then are both solutions.
        let roots = squares.map(f64::sqrt);
        let farther: [f64; BESIDE] = std::array::from_fn(|i| self.farther_t(bs[i], roots[i]));
        if farther.map(|t| self.has_radius(t)) == [true; BESIDE] {
            return Some(farther);
        }
        let nearer: [f64; BESIDE] = std::array::from_fn(|i| self.nearer_t(bs[i], roots[i]));
        let nearer = nearer.map(|t| self.with_radius(t, f64::NAN));
        Some(std::array::from_fn(|i| {
            self.with_radius(farther[i], nearer[i])
        }))
    }
}

/// t = (p - p0) · v.
#[inline]
fn linear_t(p: (f64, f64), p0: (f64, f64), v: (f64, f64)) -> f64 {
    (p.0 - p0.0) * v.0 + (p.1 - p0.1) * v.1
}

/// §"Sweep gradients": stop 0 at `start` and stop 1 at `end` (clockwise if `start > end`).
/// With equal angles only pad draws; repeat and reflect are ill-formed.
fn sweep(center: (f32, f32), start: f32, end: f32, extend: Extend) -> Option<Kind> {
    if !finite(&[center.0, center.1, start, end]) {
        return None;
    }
    let (start, end) = (f64::from(start), f64::from(end));
    let span = end - start;
    let inv_span = if span == 0.0 {
        if extend != Extend::Pad {
            return None;
        }
        None
    } else {
        Some(1.0 / span)
    };
    if inv_span.is_some_and(|v| !v.is_finite()) {
        return None;
    }
    Some(Kind::Sweep {
        center: wide(center),
        start,
        inv_span,
    })
}
