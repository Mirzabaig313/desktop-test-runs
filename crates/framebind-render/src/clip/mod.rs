//! The pixels a fragment shader's clip test keeps, as an integer rectangle.
//!
//! `outside_clip` in `shaders/common.wgsl` keeps a pixel when its centre `n + 0.5` is at or after
//! `x` and before `x + w`. The kept columns are therefore `ceil(x - 0.5)..ceil((x + w) - 0.5)`, cut
//! to the surface. Rows are the same on `y` and `h`.
//!
//! The shader rounds `x + w` to `f32` before it compares, so the sum here must be an `f32` sum too.
//! A centre is exact in `f32` up to 2^23. `x - 0.5` rounds only outside the surface, where the cut
//! hides it.

use std::ops::Range;

use crate::geometry::Size;

const HALF_PX: f32 = 0.5;

/// A rectangle of whole pixels: columns `x..x + w`, rows `y..y + h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl PixelRect {
    /// The one value for "no pixel", so that two empty clips compare equal.
    pub(crate) const EMPTY: Self = Self {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    };

    pub(crate) const fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    pub(crate) const fn columns(&self) -> Range<u32> {
        self.x..self.x + self.w
    }

    pub(crate) const fn rows(&self) -> Range<u32> {
        self.y..self.y + self.h
    }
}

/// The pixels of `surface` that `outside_clip` keeps for `clip` (x, y, w, h in px).
pub(crate) fn snap_clip(clip: [f32; 4], surface: Size) -> PixelRect {
    let [x, y, w, h] = clip;
    let columns = kept_span(x, w, surface.w);
    let rows = kept_span(y, h, surface.h);
    if columns.is_empty() || rows.is_empty() {
        return PixelRect::EMPTY;
    }
    PixelRect {
        x: columns.start,
        y: rows.start,
        w: columns.end - columns.start,
        h: rows.end - rows.start,
    }
}

/// The pixels of `0..limit` whose centre lies in `[origin, origin + extent)`. Empty for a negative
/// extent and for NaN.
fn kept_span(origin: f32, extent: f32, limit: u32) -> Range<u32> {
    let start = first_centre_at_or_after(origin, limit);
    let end = first_centre_at_or_after(origin + extent, limit);
    start..end.max(start)
}

/// The first pixel whose centre is at or after `edge`, or `limit` when there is none. NaN gives 0.
fn first_centre_at_or_after(edge: f32, limit: u32) -> u32 {
    let first = (edge - HALF_PX).ceil();
    // `as` saturates and turns NaN into 0. `limit as f32` can round up past 2^24, hence the second
    // limit.
    (first.clamp(0.0, limit as f32) as u32).min(limit)
}

pub(crate) fn area(rect: PixelRect) -> u64 {
    u64::from(rect.w) * u64::from(rect.h)
}

/// The pixels both hold.
pub(crate) fn intersect(a: PixelRect, b: PixelRect) -> PixelRect {
    let columns = a.columns().start.max(b.columns().start)..a.columns().end.min(b.columns().end);
    let rows = a.rows().start.max(b.rows().start)..a.rows().end.min(b.rows().end);
    if columns.is_empty() || rows.is_empty() {
        return PixelRect::EMPTY;
    }
    PixelRect {
        x: columns.start,
        y: rows.start,
        w: columns.end - columns.start,
        h: rows.end - rows.start,
    }
}

#[cfg(test)]
mod tests;
