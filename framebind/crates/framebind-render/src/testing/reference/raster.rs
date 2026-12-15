//! Which pixels a primitive's rectangle covers: those whose centre lies inside it.

use std::ops::Range;

use crate::clip::PixelRect;
use crate::geometry::{Rect, Size};
use crate::scene::Bounds;

/// The pixel columns and rows whose centre `(n + 0.5, m + 0.5)` lies in `r`, left and top
/// edges included, right and bottom excluded, within `surface`. A negative size covers
/// leftwards or upwards, as the rasteriser covers the mirrored quad; a NaN edge covers
/// nothing.
pub(crate) fn covered_pixels(r: Rect, surface: Size) -> (Range<u32>, Range<u32>) {
    let b = Bounds::covered(r);
    if b.is_empty() {
        return (0..0, 0..0);
    }
    (
        centres_in(b.x0, b.x1, surface.w),
        centres_in(b.y0, b.y1, surface.h),
    )
}

/// The `n` in `0..limit` with `lo <= n + 0.5 < hi`: from `ceil(lo - 0.5)` to
/// `ceil(hi - 0.5)`, end exclusive. Exact: an f32 less 0.5 is exact in f64.
fn centres_in(lo: f32, hi: f32, limit: u32) -> Range<u32> {
    let clamp = |v: f32| (f64::from(v) - 0.5).ceil().clamp(0.0, f64::from(limit)) as u32;
    let (start, end) = (clamp(lo), clamp(hi));
    start..end.max(start)
}

/// Calls `f(x, y, centre)` for each pixel `covered_pixels` gives, row by row.
pub(crate) fn for_each_covered(r: Rect, surface: Size, f: impl FnMut(u32, u32, [f32; 2])) {
    let (columns, rows) = covered_pixels(r, surface);
    for_each_pixel(columns, rows, f);
}

/// Calls `f(x, y, centre)` for each pixel `covered_pixels` gives that `clip` holds, row by
/// row: the pixels of `r` the clip test keeps, with no test per pixel. `clip` is the
/// primitive's clip snapped to the surface (`snap_clip`), so each range is one bound taken.
pub(crate) fn for_each_covered_within(
    r: Rect,
    surface: Size,
    clip: PixelRect,
    f: impl FnMut(u32, u32, [f32; 2]),
) {
    let (columns, rows) = covered_pixels(r, surface);
    for_each_pixel(
        intersect(columns, clip.columns()),
        intersect(rows, clip.rows()),
        f,
    );
}

/// The numbers in both ranges; empty when they share none.
pub(super) fn intersect(a: Range<u32>, b: Range<u32>) -> Range<u32> {
    a.start.max(b.start)..a.end.min(b.end)
}

fn for_each_pixel(columns: Range<u32>, rows: Range<u32>, mut f: impl FnMut(u32, u32, [f32; 2])) {
    for y in rows {
        for x in columns.clone() {
            f(x, y, [x as f32 + 0.5, y as f32 + 0.5]);
        }
    }
}
