//! Blending into an `*_SRGB` attachment: premultiplied over in linear light, with the destination
//! read from and written to 8 bits each time.

use std::sync::OnceLock;

use crate::color::srgb_to_linear;

/// The sRGB transfer for one 8-bit channel by tables, so no `powf` runs per pixel.
pub(crate) struct SrgbTables {
    decoded: [f32; 256],
    /// `thresholds[k]` is the linear value of the encoded midpoint `(k + 0.5) / 255`. A value at or
    /// above it encodes to at least `k + 1`. This rounds to the nearest encoded value, as a GPU
    /// does, not to the nearest linear one.
    thresholds: [f32; 255],
}

impl SrgbTables {
    fn new() -> Self {
        Self {
            decoded: std::array::from_fn(|b| srgb_to_linear(b as f32 / 255.0)),
            thresholds: std::array::from_fn(|k| srgb_to_linear((k as f32 + 0.5) / 255.0)),
        }
    }

    pub(crate) fn decode(&self, b: u8) -> f32 {
        self.decoded[usize::from(b)]
    }

    /// Below 0 and NaN are 0, above 1 is 255.
    pub(crate) fn encode(&self, v: f32) -> u8 {
        self.thresholds.partition_point(|t| *t <= v) as u8
    }
}

pub(crate) fn srgb() -> &'static SrgbTables {
    static TABLES: OnceLock<SrgbTables> = OnceLock::new();
    TABLES.get_or_init(SrgbTables::new)
}

/// The curve applies to red, green and blue. Alpha is linear.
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

/// Blends the premultiplied `src` over `pixel` with `ONE, ONE_MINUS_SRC_ALPHA` on every channel.
/// `src` is clamped to 0..=1, as a fixed-point attachment does.
pub(crate) fn blend_into(pixel: &mut [u8], src: [f32; 4]) {
    let dst = decode_pixel(pixel);
    let src = src.map(|v| v.clamp(0.0, 1.0));
    let keep = 1.0 - src[3];
    let out = [0, 1, 2, 3].map(|c| src[c] + dst[c] * keep);
    pixel.copy_from_slice(&encode_pixel(out));
}
