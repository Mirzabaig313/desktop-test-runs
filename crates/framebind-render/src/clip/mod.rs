//! The clip snapped to whole pixels: the pixels a fragment shader's clip test keeps, as an
//! integer rectangle.
//!
//! Every fragment shader keeps a pixel when `outside_clip` (`shaders/common.wgsl`) says its
//! centre `(n + 0.5, m + 0.5)` is inside the clip `(x, y, w, h)`: the centre is not less than
//! `x`, and it is less than `x + w`, where the sum is rounded to `f32` first, as the shader
//! computes `clip.xy + clip.zw`. The test is one comparison on each axis, so the kept pixels
//! are a rectangle, and [`snap_clip`] gives it:
//!
//! - the kept columns are `ceil(x - 0.5)` up to, not including, `ceil(fl(x + w) - 0.5)`, each
//!   subtraction in `f32`; the kept rows are the same on `y` and `h`;
//! - they are intersected with the surface, `[0, width) x [0, height)`, so the result needs
//!   no coordinate limit of its own;
//! - a clip that snaps to nothing, a negative size and NaN give [`PixelRect::EMPTY`].
//!
//! **Why it equals the fragment test.** A centre `n + 0.5` is exact in `f32` for `n` below
//! 2^23, so `n + 0.5 >= x` holds exactly when `n >= x - 0.5`, and `n` is an integer, so that is
//! `n >= ceil(x - 0.5)`. For `x >= 0.5` the subtraction `x - 0.5` is exact in `f32` below
//! 2^23, so the ceiling is the real one; for `x` below 0.5 it can round, but only where the
//! result is at most 0, which the surface intersection raises to 0 either way. The right edge
//! is the same on `fl(x + w)`: `n + 0.5 < e` holds exactly when `n < ceil(e - 0.5)`. The sum
//! is rounded before the comparison in the shader, so it is rounded here: a clip whose exact
//! sum is a quarter of an `f32` step past a half pixel has the f32 sum on the half pixel, and
//! the shader drops that centre. An edge at or past 2^23 gives a value at or past every
//! column, so the clamp to the surface hides the rounding of `x - 0.5` there.
//!
//! **What the tests cover.** Each compares `snap_clip` with the replica of `outside_clip` pixel
//! by pixel. One takes every half pixel `k + 0.5` and its two `f32` neighbours, as a left edge
//! and as a right edge, for `k` from 0 to the Poco's width on columns and its height on rows,
//! and for `k` from 8,190 to 8,194 and from 16,318 to 16,383 on a 16,384 px row. Another
//! sweeps every left edge and every right edge at 1/64 px steps over a 64 px row and over the
//! last 64 px before 16,384, the largest surface this crate targets, where `f32` is coarsest.
//! A third builds the clip through `Scene::push_clip`, whose stored width is rounded.
//!
//! **Two limits.** A surface wider than 2^23 px is outside the claim (a centre is no longer
//! exact); no device has one. A clip with a NaN edge keeps every pixel in the shader (every
//! comparison with NaN is false) and nothing here; the scene never makes one, because
//! [`Scene::push_clip`](crate::scene::Scene::push_clip) intersects with `f32::max` and
//! `f32::min`, which drop a NaN.
//!
//! The function is pure and allocates nothing.

use std::ops::Range;

use crate::geometry::Size;

/// Half a pixel: a pixel's centre is its corner plus this.
const HALF_PX: f32 = 0.5;

/// A rectangle of whole pixels: columns `x..x + w`, rows `y..y + h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PixelRect {
    /// The first column.
    pub x: u32,
    /// The first row.
    pub y: u32,
    /// The number of columns.
    pub w: u32,
    /// The number of rows.
    pub h: u32,
}

impl PixelRect {
    /// No pixel. Every empty snap is this value, so two empty clips compare equal.
    pub(crate) const EMPTY: Self = Self {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    };

    /// Whether the rectangle holds no pixel.
    pub(crate) const fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    /// The columns it holds.
    pub(crate) const fn columns(&self) -> Range<u32> {
        self.x..self.x + self.w
    }

    /// The rows it holds.
    pub(crate) const fn rows(&self) -> Range<u32> {
        self.y..self.y + self.h
    }
}

/// The pixels of `surface` whose centre the fragment shaders' `outside_clip` keeps for `clip`
/// (x, y, w, h in px). The module doc has the rule and the proof that it matches.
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

/// The pixels `0..limit` whose centre lies in `[origin, fl(origin + extent))`, as a range.
/// Empty for a negative extent and for NaN.
fn kept_span(origin: f32, extent: f32, limit: u32) -> Range<u32> {
    let start = first_centre_at_or_after(origin, limit);
    let end = first_centre_at_or_after(origin + extent, limit);
    start..end.max(start)
}

/// The least pixel `n` in `0..=limit` with `n + 0.5 >= edge`: `ceil(edge - 0.5)` in `f32`,
/// held in `0..=limit`. `limit` itself means no pixel qualifies. NaN gives 0.
fn first_centre_at_or_after(edge: f32, limit: u32) -> u32 {
    let first = (edge - HALF_PX).ceil();
    // A float to integer `as` saturates and turns NaN into 0, so the clamp's NaN is safe.
    // `limit as f32` rounds for a limit past 2^24, so the cast result is held to `limit` too.
    (first.clamp(0.0, limit as f32) as u32).min(limit)
}

#[cfg(test)]
mod tests;
