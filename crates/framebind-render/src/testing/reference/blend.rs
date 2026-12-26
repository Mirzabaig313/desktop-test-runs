//! Blending as the pipelines do it, into an `*_SRGB` attachment: premultiplied over in linear
//! light, with the destination read from and written back to 8 bits each time.

use std::sync::OnceLock;

use crate::color::srgb_to_linear;

/// The sRGB transfer for one 8-bit channel, by tables. Decoding reads a table made with the
/// formula; encoding searches the 255 points where the nearest byte changes, so no `powf`
/// runs per pixel.
pub(crate) struct SrgbTables {
    /// The linear value of each byte.
    decoded: [f32; 256],
    /// `thresholds[k]` is the linear value of the encoded midpoint `(k + 0.5) / 255`: a value at
    /// or above it encodes to `k + 1` or more. Rounding is to the nearest encoded value, as a
    /// GPU's conversion rounds, not to the nearest decoded one.
    thresholds: [f32; 255],
}

impl SrgbTables {
    fn new() -> Self {
        Self {
            decoded: std::array::from_fn(|b| srgb_to_linear(b as f32 / 255.0)),
            thresholds: std::array::from_fn(|k| srgb_to_linear((k as f32 + 0.5) / 255.0)),
        }
    }

    /// The linear value of the encoded byte `b`.
    pub(crate) fn decode(&self, b: u8) -> f32 {
        self.decoded[usize::from(b)]
    }

    /// The byte nearest to the linear value `v` in the encoded domain; below 0 is 0, above 1
    /// is 255, NaN is 0.
    pub(crate) fn encode(&self, v: f32) -> u8 {
        // At most 255 thresholds lie at or below `v`; NaN is below none.
        self.thresholds.partition_point(|t| *t <= v) as u8
    }
}

/// The tables, made once.
pub(crate) fn srgb() -> &'static SrgbTables {
    static TABLES: OnceLock<SrgbTables> = OnceLock::new();
    TABLES.get_or_init(SrgbTables::new)
}

/// A linear premultiplied colour as the attachment stores it: the colour channels encoded to
/// sRGB, alpha linear (an `*_SRGB` format applies the curve to R, G and B only).
pub(crate) fn encode_pixel(linear: [f32; 4]) -> [u8; 4] {
    let tables = srgb();
    let alpha = (linear[3].clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        tables.encode(linear[0]),
        tables.encode(linear[1]),
        tables.encode(linear[2]),
        alpha,
    ]
}

fn decode_pixel(bytes: &[u8]) -> [f32; 4] {
    let tables = srgb();
    [
        tables.decode(bytes[0]),
        tables.decode(bytes[1]),
        tables.decode(bytes[2]),
        f32::from(bytes[3]) / 255.0,
    ]
}

/// One draw's write at one pixel: reads the 8-bit destination, decodes it, blends `src`
/// (premultiplied, clamped to 0..=1 as a fixed-point attachment clamps it) over it with
/// `ONE, ONE_MINUS_SRC_ALPHA` on every channel, encodes and writes 8 bits.
pub(crate) fn blend_into(pixel: &mut [u8], src: [f32; 4]) {
    let dst = decode_pixel(pixel);
    let src = src.map(|v| v.clamp(0.0, 1.0));
    let keep = 1.0 - src[3];
    let out = [0, 1, 2, 3].map(|c| src[c] + dst[c] * keep);
    pixel.copy_from_slice(&encode_pixel(out));
}
