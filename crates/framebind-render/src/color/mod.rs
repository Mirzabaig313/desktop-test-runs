/// Straight (non-premultiplied) sRGB color, 8 bits per channel: red, green, blue, alpha
/// (255 is opaque).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

pub(crate) fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts straight sRGB to linear RGB premultiplied by alpha.
pub fn to_linear_premul(c: Rgba) -> [f32; 4] {
    let a = f32::from(c.3) / 255.0;
    let lin = |v: u8| srgb_to_linear(f32::from(v) / 255.0) * a;
    [lin(c.0), lin(c.1), lin(c.2), a]
}

#[cfg(test)]
mod tests;
