//! The drawing surface: premultiplied sRGB RGBA in `f32` per channel, so layers and gradients
//! keep their precision until [`Canvas::to_rgba8`] rounds once at the end.

use ttf_parser::RgbaColor;

/// Premultiplied RGBA, each channel in 0..=1, colour never above alpha.
pub(super) type Pixel = [f32; 4];

pub(super) struct Canvas {
    width: usize,
    pixels: Vec<Pixel>,
}

impl Canvas {
    /// A transparent canvas. The caller keeps `width * height` small (see `MAX_SIDE`).
    pub(super) fn new(width: u32, height: u32) -> Self {
        Canvas {
            width: width as usize,
            pixels: vec![[0.0; 4]; width as usize * height as usize],
        }
    }

    pub(super) fn pixels(&self) -> &[Pixel] {
        &self.pixels
    }

    pub(super) fn pixels_mut(&mut self) -> &mut [Pixel] {
        &mut self.pixels
    }

    /// Draws `shade` (premultiplied, by pixel column and row) source-over onto every pixel,
    /// scaled by `coverage` (`None` covers the whole canvas). `shade` gives `None` where the
    /// paint has no color (outside a radial gradient's cone, a NaN in the geometry).
    pub(super) fn fill(
        &mut self,
        coverage: Option<&[u8]>,
        mut shade: impl FnMut(usize, usize) -> Option<Pixel>,
    ) {
        if self.width == 0 {
            return;
        }
        for (i, dst) in self.pixels.iter_mut().enumerate() {
            let cov = match coverage {
                Some(mask) => match mask.get(i) {
                    Some(0) | None => continue,
                    Some(&c) => f32::from(c) / 255.0,
                },
                None => 1.0,
            };
            let Some(src) = shade(i % self.width, i / self.width) else {
                continue;
            };
            let keep = 1.0 - src[3] * cov;
            for c in 0..4 {
                dst[c] = src[c] * cov + dst[c] * keep;
            }
        }
    }

    /// Premultiplied RGBA8, row-major. Channels are clamped to 0..=1 and colour to alpha, so
    /// the bytes are always valid premultiplied pixels.
    pub(super) fn to_rgba8(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for p in &self.pixels {
            let a = p[3].clamp(0.0, 1.0);
            for &c in &p[..3] {
                out.push(to_u8(c.clamp(0.0, a)));
            }
            out.push(to_u8(a));
        }
        out
    }
}

/// Its pixels are wiped when it goes: a glyph's drawing can tell what text was shown.
impl Drop for Canvas {
    fn drop(&mut self) {
        crate::atlas::wipe(self.pixels.as_flattened_mut());
    }
}

/// 0..=1 to 0..=255, rounded. NaN (never expected) becomes 0.
fn to_u8(v: f32) -> u8 {
    (v * 255.0).round() as u8
}

/// A straight sRGB palette color as a premultiplied pixel.
pub(super) fn premultiply(color: RgbaColor) -> Pixel {
    let a = f32::from(color.alpha) / 255.0;
    [
        f32::from(color.red) / 255.0 * a,
        f32::from(color.green) / 255.0 * a,
        f32::from(color.blue) / 255.0 * a,
        a,
    ]
}

/// Multiplies coverage `into` by `by`, pixel by pixel (intersecting two clips).
pub(super) fn intersect(into: &mut [u8], by: &[u8]) {
    for (a, &b) in into.iter_mut().zip(by) {
        *a = ((u16::from(*a) * u16::from(b) + 127) / 255) as u8;
    }
}
