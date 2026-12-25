//! Which pixels a primitive's rectangle covers: those whose centre lies inside it.

use std::ops::Range;

use super::shaders::SurfacePx;
use crate::clip::PixelRect;
use crate::geometry::{Rect, Size};
use crate::scene::Bounds;

/// The pixel columns and rows whose centre `(n + 0.5, m + 0.5)` lies in `r`, left and top
/// edges included, right and bottom excluded, within `surface`. A negative size covers
/// leftwards or upwards, as the rasteriser covers the mirrored quad; a NaN edge covers
/// nothing.
pub(crate) fn covered_pixels(r: Rect, surface: Size) -> (Range<u32>, Range<u32>) {
    covered_in_pass(r, surface, SurfacePx::MainPass)
}

/// The pixel columns and rows of a target of `size` whose centre, on the surface as `pass` maps it,
/// lies in `r`, with the edges of [`covered_pixels`].
fn covered_in_pass(r: Rect, size: Size, pass: SurfacePx) -> (Range<u32>, Range<u32>) {
    let b = Bounds::covered(r);
    if b.is_empty() {
        return (0..0, 0..0);
    }
    let ([x, y], scale) = pass.map();
    (
        centres_in(b.x0, b.x1, size.w, (x, scale)),
        centres_in(b.y0, b.y1, size.h, (y, scale)),
    )
}

/// The `n` in `0..limit` with `lo <= origin + scale * (n + 0.5) < hi`: from
/// `ceil((lo - origin) / scale - 0.5)` to the same of `hi`, end exclusive. Exact for the main pass
/// (an f32 less 0.5 is exact in f64) and for the backdrop's whole origin and scale of 2.
fn centres_in(lo: f32, hi: f32, limit: u32, (origin, scale): (f64, f64)) -> Range<u32> {
    let clamp = |v: f32| {
        let centre = (f64::from(v) - origin) / scale;
        (centre - 0.5).ceil().clamp(0.0, f64::from(limit)) as u32
    };
    let (start, end) = (clamp(lo), clamp(hi));
    start..end.max(start)
}

/// Calls `f(x, y, centre)` for each pixel `covered_pixels` gives, row by row.
pub(crate) fn for_each_covered(r: Rect, surface: Size, f: impl FnMut(u32, u32, [f32; 2])) {
    let (columns, rows) = covered_pixels(r, surface);
    for_each_pixel(columns, rows, f);
}

/// Calls `f(x, y, position)` for each fragment of `r` on a target of `size` drawn in `pass`, row by
/// row: the pixels [`covered_in_pass`] gives, each with the position on the surface that the
/// shaders of `pass` read through `surface_px`.
pub(crate) fn for_each_fragment(
    r: Rect,
    size: Size,
    pass: SurfacePx,
    mut f: impl FnMut(u32, u32, [f32; 2]),
) {
    let (columns, rows) = covered_in_pass(r, size, pass);
    for_each_pixel(columns, rows, |x, y, centre| f(x, y, pass.of(centre)));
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
