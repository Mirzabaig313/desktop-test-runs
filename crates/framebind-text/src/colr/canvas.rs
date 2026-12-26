//! The drawing surface: premultiplied sRGB RGBA in `f32` per channel, so layers and gradients
//! keep their precision until [`Canvas::to_rgba8`] rounds once at the end.

use super::area::Area;
use super::gradient::{BESIDE, Shader};
use crate::raster::wiped::WipedBytes;

/// Premultiplied RGBA, each channel in 0..=1, colour never above alpha.
pub(super) type Pixel = [f32; 4];

pub(super) const CLEAR: Pixel = [0.0; 4];

/// The share of a pixel each coverage byte stands for, from 0 to 1.
static SHARES: [f32; 256] = {
    let mut shares = [0.0; 256];
    let mut c = 0;
    while c < 256 {
        shares[c] = c as f32 / 255.0;
        c += 1;
    }
    shares
};

/// Pixels of a part of the glyph's canvas: the whole of it, or the box a layer can be painted in.
pub(super) struct Canvas {
    area: Area,
    /// None until the first is written: a layer often waits, clear, for the ones above it.
    pixels: Vec<Pixel>,
    /// A box around every pixel written: those outside it are [`CLEAR`].
    inked: Area,
}

/// The coverage of a clip, one byte for each pixel of the box it can cover. Outside it the clip
/// covers nothing.
pub(super) struct Clip {
    pub(super) area: Area,
    /// Wiped when the clip goes: the coverage of a glyph's outlines can tell what text was shown.
    pub(super) mask: WipedBytes,
    /// How many pixels it covers at all: a paint works out its color for those alone.
    pub(super) covered: u64,
}

impl Clip {
    /// The clip of `mask` over `area`, cut by the clip `around` it.
    pub(super) fn new(area: Area, mut mask: WipedBytes, around: Option<&Clip>) -> Self {
        if let Some(around) = around {
            for y in area.rows() {
                let by = &around.mask[around.area.span(y, area)];
                intersect(&mut mask[area.span(y, area)], by);
            }
        }
        let covered = covered(&mask);
        Clip {
            area,
            mask,
            covered,
        }
    }
}

impl Canvas {
    /// A transparent canvas of `area`. The caller keeps it small (see `MAX_SIDE`).
    pub(super) fn new(area: Area) -> Self {
        Canvas {
            area,
            pixels: Vec::new(),
            inked: Area::EMPTY,
        }
    }

    pub(super) fn area(&self) -> Area {
        self.area
    }

    pub(super) fn inked(&self) -> Area {
        self.inked
    }

    /// Makes ready to write to the pixels of `area`, a box within the canvas's.
    pub(super) fn ink(&mut self, area: Area) {
        self.inked = self.inked.around(area);
        if self.pixels.is_empty() && !area.is_empty() {
            self.pixels = vec![CLEAR; self.area.pixels()];
        }
    }

    /// The pixels of `part`, a box within the canvas's, in its row `y`.
    pub(super) fn row(&self, y: u32, part: Area) -> &[Pixel] {
        &self.pixels[self.area.span(y, part)]
    }

    pub(super) fn row_mut(&mut self, y: u32, part: Area) -> &mut [Pixel] {
        &mut self.pixels[self.area.span(y, part)]
    }

    /// The box a paint within `clip` can change (`None` for no clip).
    pub(super) fn paintable(&self, clip: Option<&Clip>) -> Area {
        clip.map_or(self.area, |clip| clip.area.within(self.area))
    }

    /// Draws the gradient of `shader` source-over onto every pixel, scaled by the coverage of
    /// `clip` (`None` covers the whole canvas). A pixel where it has no color (outside a radial
    /// gradient's cone, a NaN in the geometry) stays as it is.
    pub(super) fn fill(&mut self, clip: Option<&Clip>, shader: &mut Shader<'_>) {
        let part = self.paintable(clip);
        self.ink(part);
        for y in part.rows() {
            let row = &mut self.pixels[self.area.span(y, part)];
            let coverage = clip.map(|clip| &clip.mask[clip.area.span(y, part)]);
            for (i, dst) in row.chunks_mut(BESIDE).enumerate() {
                let start = i * BESIDE;
                let mut covers = [0; BESIDE];
                match coverage {
                    Some(c) => covers[..dst.len()].copy_from_slice(&c[start..start + dst.len()]),
                    None => covers[..dst.len()].fill(u8::MAX),
                }
                paint_shaded(dst, covers, (part.left() + start as u32, y), shader);
            }
        }
    }

    /// Draws `color` as [`Canvas::fill`] draws a paint that has the same color everywhere.
    pub(super) fn fill_solid(&mut self, clip: Option<&Clip>, color: Pixel) {
        let part = self.paintable(clip);
        self.ink(part);
        for y in part.rows() {
            let row = &mut self.pixels[self.area.span(y, part)];
            match clip {
                None => row.iter_mut().for_each(|dst| paint_over(dst, color, 1.0)),
                Some(clip) => paint_covered(row, &clip.mask[clip.area.span(y, part)], color),
            }
        }
    }

    /// Premultiplied RGBA8, row-major. Channels are clamped to 0..=1 and colour to alpha, so
    /// the bytes are always valid premultiplied pixels.
    pub(super) fn to_rgba8(&self) -> Vec<u8> {
        let mut out = vec![0; self.area.pixels() * 4];
        for y in self.inked.rows() {
            let span = self.area.span(y, self.inked);
            let bytes = out[span.start * 4..span.end * 4].as_chunks_mut::<4>().0;
            for (out, p) in bytes.iter_mut().zip(&self.pixels[span]) {
                *out = to_bytes(*p);
            }
        }
        out
    }
}

/// Its pixels are wiped when it goes: a glyph's drawing can tell what text was shown. Those never
/// written are zeros already.
impl Drop for Canvas {
    fn drop(&mut self) {
        for y in self.inked.rows() {
            let row = &mut self.pixels[self.area.span(y, self.inked)];
            row.fill(CLEAR);
            #[cfg(test)]
            crate::atlas::count_wiped(size_of_val(row));
        }
        // Keeps the writes from being removed as dead stores before the free that follows.
        zeroize::optimization_barrier(self.pixels.as_slice());
    }
}

/// `src` source-over onto `dst`, scaled by `coverage`.
#[inline]
fn paint_over(dst: &mut Pixel, src: Pixel, coverage: f32) {
    let keep = 1.0 - src[3] * coverage;
    for c in 0..4 {
        dst[c] = src[c] * coverage + dst[c] * keep;
    }
}

/// `color` source-over onto `row`, scaled by the `coverage` of each of its pixels. Most pixels of a
/// shape are ones it covers wholly or not at all, so eight of a kind are done at once: an opaque
/// color replaces what it covers. What is left has no branch for a pixel, as no coverage at all
/// leaves it as it is.
fn paint_covered(row: &mut [Pixel], coverage: &[u8], color: Pixel) {
    let is_opaque = color[3] == 1.0;
    let (eights, last) = row.as_chunks_mut::<8>();
    let (covers, last_covers) = coverage.as_chunks::<8>();
    for (dst, covers) in eights.iter_mut().zip(covers) {
        match u64::from_ne_bytes(*covers) {
            0 => {}
            u64::MAX if is_opaque => *dst = [color; 8],
            _ => {
                for (dst, c) in dst.iter_mut().zip(covers) {
                    paint_over(dst, color, SHARES[usize::from(*c)]);
                }
            }
        }
    }
    for (dst, c) in last.iter_mut().zip(last_covers) {
        paint_over(dst, color, SHARES[usize::from(*c)]);
    }
}

/// The fewest pixels of [`BESIDE`] whose places are worked out side by side with those of the others:
/// for fewer, one by one takes less.
const MIN_BESIDE: u32 = 5;

/// The gradient of `shader` source-over onto `row`, at most [`BESIDE`] pixels from the one at column
/// and row `(x, y)` on, scaled by the coverage of each: 0 past the end of the row.
fn paint_shaded(
    row: &mut [Pixel],
    covers: [u8; BESIDE],
    (x, y): (u32, u32),
    shader: &mut Shader<'_>,
) {
    if covers == [0; BESIDE] {
        return;
    }
    let covered = covers.iter().map(|c| u32::from(*c > 0)).sum::<u32>();
    if covered < MIN_BESIDE {
        paint_few(row, covers, (x, y), shader);
        return;
    }
    let mut places = None;
    if shader.has_places() {
        let Some(found) = shader.places(x, y) else {
            return;
        };
        if let Some(colors) = shader.colors(&found) {
            // No branch for a pixel: one that is not covered stays as it is.
            for ((dst, src), c) in row.iter_mut().zip(colors).zip(covers) {
                paint_over(dst, src, SHARES[usize::from(c)]);
            }
            return;
        }
        places = Some(found);
    }
    for (i, (dst, c)) in row.iter_mut().zip(covers).enumerate() {
        if c == 0 {
            continue;
        }
        let place = match &places {
            Some(places) => places[i],
            None => shader.place(x + i as u32, y),
        };
        if let Some(src) = shader.color(place) {
            paint_over(dst, src, SHARES[usize::from(c)]);
        }
    }
}

/// [`paint_shaded`] where few of the pixels are covered: it goes from one of those to the next.
fn paint_few(row: &mut [Pixel], covers: [u8; BESIDE], (x, y): (u32, u32), shader: &mut Shader<'_>) {
    let mut left = u64::from_le_bytes(covers);
    while left != 0 {
        let i = left.trailing_zeros() as usize / 8;
        left &= !(0xFF << (8 * i));
        let place = shader.place(x + i as u32, y);
        // A NaN has no color. Outside a cone that is all there is to find out.
        if !place.is_nan()
            && let Some(src) = shader.color(place)
        {
            paint_over(&mut row[i], src, SHARES[usize::from(covers[i])]);
        }
    }
}

/// How many bytes of `mask` are not 0. Counted in bytes, which hold the count of 255.
fn covered(mask: &[u8]) -> u64 {
    let count = |bytes: &[u8]| bytes.iter().map(|c| u8::from(*c > 0)).sum::<u8>();
    mask.chunks(255).map(|bytes| u64::from(count(bytes))).sum()
}

/// A pixel as RGBA8: each channel held to 0..=1 and to alpha, then rounded to 0..=255. NaN (never
/// expected) becomes 0.
#[inline]
fn to_bytes(p: Pixel) -> [u8; 4] {
    // Not `clamp(0.0, a)`, whose check of its bounds keeps the channels from being one vector.
    let a = p[3].clamp(0.0, 1.0);
    p.map(|c| (c.max(0.0).min(a) * 255.0).round() as u8)
}

/// A straight sRGB RGBA8 color as a premultiplied pixel.
pub(super) fn premultiply([red, green, blue, alpha]: [u8; 4]) -> Pixel {
    let a = f32::from(alpha) / 255.0;
    [
        f32::from(red) / 255.0 * a,
        f32::from(green) / 255.0 * a,
        f32::from(blue) / 255.0 * a,
        a,
    ]
}

/// Multiplies coverage `into` by `by`, pixel by pixel (intersecting two clips).
fn intersect(into: &mut [u8], by: &[u8]) {
    for (a, &b) in into.iter_mut().zip(by) {
        *a = ((u16::from(*a) * u16::from(b) + 127) / 255) as u8;
    }
}
