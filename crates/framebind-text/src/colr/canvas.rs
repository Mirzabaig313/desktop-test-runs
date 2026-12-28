//! The drawing surface: premultiplied sRGB RGBA in `f32`, rounded only once, in
//! [`Canvas::to_rgba8`].

use super::area::Area;
use super::gradient::{BESIDE, Shader};
use crate::raster::wiped::WipedBytes;

/// Premultiplied RGBA, each channel in 0..=1 and colour never above alpha.
pub(super) type Pixel = [f32; 4];

pub(super) const CLEAR: Pixel = [0.0; 4];

/// Each coverage byte as a share from 0 to 1.
static SHARES: [f32; 256] = {
    let mut shares = [0.0; 256];
    let mut c = 0;
    while c < 256 {
        shares[c] = c as f32 / 255.0;
        c += 1;
    }
    shares
};

/// The whole of a glyph's canvas, or the box a layer can be painted in.
pub(super) struct Canvas {
    area: Area,
    /// Empty until the first write, because a layer often stays clear while the ones above it are
    /// drawn.
    pixels: Vec<Pixel>,
    /// A box around every pixel written. Those outside it are [`CLEAR`].
    inked: Area,
}

/// The coverage of a clip, one byte per pixel of `area`. Outside it the clip covers nothing.
pub(super) struct Clip {
    pub(super) area: Area,
    /// Wiped on drop, because the shapes can tell what text was shown.
    pub(super) mask: WipedBytes,
    /// The number of pixels with any coverage. Paints are charged by it.
    pub(super) covered: u64,
}

impl Clip {
    /// The clip of `mask` over `area`, intersected with the clip `around` it.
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
    /// A transparent canvas. The caller limits its size (`MAX_SIDE`).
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

    /// Call this before writing to `area`, which must lie within the canvas.
    pub(super) fn ink(&mut self, area: Area) {
        self.inked = self.inked.around(area);
        if self.pixels.is_empty() && !area.is_empty() {
            self.pixels = vec![CLEAR; self.area.pixels()];
        }
    }

    /// Row `y` of `part`, which must lie within the canvas.
    pub(super) fn row(&self, y: u32, part: Area) -> &[Pixel] {
        &self.pixels[self.area.span(y, part)]
    }

    pub(super) fn row_mut(&mut self, y: u32, part: Area) -> &mut [Pixel] {
        &mut self.pixels[self.area.span(y, part)]
    }

    /// The box that a paint within `clip` can change.
    pub(super) fn paintable(&self, clip: Option<&Clip>) -> Area {
        clip.map_or(self.area, |clip| clip.area.within(self.area))
    }

    /// Paints a gradient source-over, scaled by the coverage of `clip`. Pixels where the gradient
    /// has no colour stay unchanged.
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

    /// Paints one colour source-over, scaled by the coverage of `clip`.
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

    /// Premultiplied RGBA8, row by row. Channels are clamped to 0..=1 and colour to alpha.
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

/// Wipes the pixels, because a glyph's drawing can tell what text was shown. Pixels never written
/// are zero already.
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

#[inline]
fn paint_over(dst: &mut Pixel, src: Pixel, coverage: f32) {
    let keep = 1.0 - src[3] * coverage;
    for c in 0..4 {
        dst[c] = src[c] * coverage + dst[c] * keep;
    }
}

/// Paints `color` over `row`. Most pixels are covered wholly or not at all, so eight of a kind are
/// handled at once.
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

/// With fewer covered pixels than this, one by one is faster than [`BESIDE`] at once.
const MIN_BESIDE: u32 = 5;

/// Paints up to [`BESIDE`] pixels of a gradient, starting at column and row `(x, y)`. `covers` is 0
/// past the end of the row.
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
            // Without a branch per pixel. One that is not covered stays unchanged.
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

/// [`paint_shaded`] for few covered pixels.
fn paint_few(row: &mut [Pixel], covers: [u8; BESIDE], (x, y): (u32, u32), shader: &mut Shader<'_>) {
    let mut left = u64::from_le_bytes(covers);
    while left != 0 {
        let i = left.trailing_zeros() as usize / 8;
        left &= !(0xFF << (8 * i));
        let place = shader.place(x + i as u32, y);
        // Outside a cone every place is NaN.
        if !place.is_nan()
            && let Some(src) = shader.color(place)
        {
            paint_over(&mut row[i], src, SHARES[usize::from(covers[i])]);
        }
    }
}

/// How many bytes of `mask` are not 0. A `u8` can count 255 of them.
fn covered(mask: &[u8]) -> u64 {
    let count = |bytes: &[u8]| bytes.iter().map(|c| u8::from(*c > 0)).sum::<u8>();
    mask.chunks(255).map(|bytes| u64::from(count(bytes))).sum()
}

/// Clamps each channel to 0..=1 and to alpha, then rounds. NaN becomes 0.
#[inline]
fn to_bytes(p: Pixel) -> [u8; 4] {
    // `clamp(0.0, a)` would check its bounds, which prevents vectorising.
    let a = p[3].clamp(0.0, 1.0);
    p.map(|c| (c.max(0.0).min(a) * 255.0).round() as u8)
}

pub(super) fn premultiply([red, green, blue, alpha]: [u8; 4]) -> Pixel {
    let a = f32::from(alpha) / 255.0;
    [
        f32::from(red) / 255.0 * a,
        f32::from(green) / 255.0 * a,
        f32::from(blue) / 255.0 * a,
        a,
    ]
}

fn intersect(into: &mut [u8], by: &[u8]) {
    for (a, &b) in into.iter_mut().zip(by) {
        *a = ((u16::from(*a) * u16::from(b) + 127) / 255) as u8;
    }
}
