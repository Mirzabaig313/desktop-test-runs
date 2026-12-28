//! Which pixels a rectangle covers: those whose centre lies inside it.

use std::ops::Range;

use super::shaders::SurfacePx;
use crate::clip::PixelRect;
use crate::geometry::{Rect, Size};
use crate::scene::Bounds;

/// The columns and rows whose centre lies in `r`, left and top edges included, right and bottom
/// excluded. A negative size covers leftwards or upwards, and a NaN edge covers nothing.
pub(crate) fn covered_pixels(r: Rect, surface: Size) -> (Range<u32>, Range<u32>) {
    covered_in_pass(r, surface, SurfacePx::MainPass)
}

/// [`covered_pixels`] on a target that `pass` maps to the surface.
fn covered_in_pass(r: Rect, size: Size, pass: SurfacePx) -> (Range<u32>, Range<u32>) {
    let b = Bounds::covered(r);
    if b.is_empty() {
        return (0..0, 0..0);
    }
    let [x, y] = pass.origin();
    (
        centres_in(b.x0, b.x1, size.w, x),
        centres_in(b.y0, b.y1, size.h, y),
    )
}

/// The `n` in `0..limit` with `lo <= origin + n + 0.5 < hi`. Exact for a whole `origin`, since an
/// `f32` less 0.5 is exact in `f64`.
fn centres_in(lo: f32, hi: f32, limit: u32, origin: f64) -> Range<u32> {
    let clamp = |v: f32| {
        let centre = f64::from(v) - origin;
        (centre - 0.5).ceil().clamp(0.0, f64::from(limit)) as u32
    };
    let (start, end) = (clamp(lo), clamp(hi));
    start..end.max(start)
}

/// Calls `f(x, y, centre)` for each covered pixel, row by row.
pub(crate) fn for_each_covered(r: Rect, surface: Size, f: impl FnMut(u32, u32, [f32; 2])) {
    let (columns, rows) = covered_pixels(r, surface);
    for_each_pixel(columns, rows, f);
}

/// As [`for_each_covered`], but `f` gets the position on the surface that the shaders of `pass`
/// read.
pub(crate) fn for_each_fragment(
    r: Rect,
    size: Size,
    pass: SurfacePx,
    mut f: impl FnMut(u32, u32, [f32; 2]),
) {
    let (columns, rows) = covered_in_pass(r, size, pass);
    for_each_pixel(columns, rows, |x, y, centre| f(x, y, pass.of(centre)));
}

/// As [`for_each_covered`] for the pixels inside `clip`, the primitive's snapped clip.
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
