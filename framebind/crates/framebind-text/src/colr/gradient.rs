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

    /// The color at `t`, the extend mode applied to the interval from the first to the last
    /// stop (which need not be 0 and 1).
    fn at(&self, t: f32) -> Option<Pixel> {
        if t.is_nan() {
            return None;
        }
        let stops = &self.stops;
        let (first, last) = (self.first(), self.last());
        let range = last - first;
        let t = match self.extend {
            Extend::Pad => t,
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
        };
        if t.is_nan() {
            return None;
        }
        let (Some(lo), Some(hi)) = (stops.first(), stops.last()) else {
            return None;
        };
        if t < lo.offset {
            return Some(lo.color);
        }
        if t >= hi.offset {
            return Some(hi.color);
        }
        // The last stop at or below t, and the first one above it.
        let j = stops.partition_point(|s| s.offset <= t);
        let (a, b) = (stops[j - 1], stops[j]);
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

    /// The gradient ready to evaluate, or `None` when it is ill-formed or degenerate and
    /// nothing is drawn.
    pub(super) fn shader(&self) -> Option<Shader<'_>> {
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
        })
    }
}

enum Kind {
    /// t = (p - p0) · v / |v|², with `v` already divided by |v|².
    Linear { p0: (f64, f64), v: (f64, f64) },
    Radial {
        c0: (f64, f64),
        cd: (f64, f64),
        r0: f64,
        dr: f64,
        /// |cd|² - dr², the quadratic's leading coefficient.
        a: f64,
        /// Below this |a| the quadratic is treated as linear.
        a_eps: f64,
    },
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
}

impl Shader<'_> {
    /// The premultiplied color at font-space point `(x, y)`, `None` where nothing is painted.
    pub(super) fn at(&self, x: f32, y: f32) -> Option<Pixel> {
        let (x, y) = (f64::from(x), f64::from(y));
        let t = match self.kind {
            Kind::Linear { p0, v } => (x - p0.0) * v.0 + (y - p0.1) * v.1,
            Kind::Radial {
                c0,
                cd,
                r0,
                dr,
                a,
                a_eps,
            } => radial_t((x - c0.0, y - c0.1), cd, r0, dr, a, a_eps)?,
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
        };
        self.line.at(t as f32)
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
    Some(Kind::Radial {
        c0,
        cd,
        r0,
        dr,
        a,
        a_eps: 1e-9 * (cd2 + dr * dr),
    })
}

/// The largest t for which point `pd` (relative to c0) lies on the circle c(t) = c0 + t·cd,
/// r(t) = r0 + t·dr with r(t) >= 0; `None` if there is none (outside the cone). The boundary
/// r(t) = 0 counts as painted: the apex of the cone (a zero-radius circle) is a point.
///
/// |pd - t·cd|² = r(t)² gives a·t² - 2b·t + c = 0 with a = |cd|² - dr², b = pd·cd + r0·dr,
/// c = |pd|² - r0².
fn radial_t(pd: (f64, f64), cd: (f64, f64), r0: f64, dr: f64, a: f64, a_eps: f64) -> Option<f64> {
    let b = pd.0 * cd.0 + pd.1 * cd.1 + r0 * dr;
    let c = pd.0 * pd.0 + pd.1 * pd.1 - r0 * r0;
    let r = |t: f64| r0 + t * dr;
    if a.abs() <= a_eps {
        // One circle touches the other from inside: the equation is linear.
        if b == 0.0 {
            return None;
        }
        let t = c / (2.0 * b);
        return (r(t) >= 0.0).then_some(t);
    }
    let disc = b * b - a * c;
    if disc.is_nan() || disc < 0.0 {
        return None;
    }
    let s = disc.sqrt();
    let (t1, t2) = ((b + s) / a, (b - s) / a);
    let (hi, lo) = if t1 >= t2 { (t1, t2) } else { (t2, t1) };
    if r(hi) >= 0.0 {
        Some(hi)
    } else if r(lo) >= 0.0 {
        Some(lo)
    } else {
        None
    }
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
