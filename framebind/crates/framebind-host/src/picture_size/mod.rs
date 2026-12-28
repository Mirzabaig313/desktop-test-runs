//! The size a picture is decoded at, in px.

use framebind_core::image::{DecodeAsk, ImageHeader, MAX_DECODED_IMAGE_BYTES};

#[cfg(test)]
mod tests;

/// The bytes of an `RGBA_8888` pixel.
pub const PIXEL_BYTES: usize = 4;

/// The most pixels of one decoded picture.
pub const MAX_DECODED_PIXELS: u64 = (MAX_DECODED_IMAGE_BYTES / PIXEL_BYTES) as u64;

/// The sides to decode at, in px, each at least 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sides {
    width_px: u32,
    height_px: u32,
}

impl Sides {
    /// Unchecked sides.
    pub const fn new(width_px: u32, height_px: u32) -> Sides {
        Sides {
            width_px,
            height_px,
        }
    }

    /// In px.
    pub fn width_px(self) -> u32 {
        self.width_px
    }

    /// In px.
    pub fn height_px(self) -> u32 {
        self.height_px
    }

    /// Shrinks the sides, keeping their aspect, to at most [`MAX_DECODED_PIXELS`].
    fn within_byte_cap(self) -> Sides {
        let (width, height) = (u64::from(self.width_px), u64::from(self.height_px));
        if width * height <= MAX_DECODED_PIXELS {
            return self;
        }
        // Both roundings are down, so the product stays within the cap.
        let narrowed = (MAX_DECODED_PIXELS * width / height).isqrt().max(1);
        Sides {
            width_px: narrowed as u32,
            height_px: (narrowed * height / width).max(1) as u32,
        }
    }
}

/// `side` scaled by `to / from`, rounded, at least 1.
fn scaled(side: u32, to: u32, from: u32) -> u32 {
    let (side, to, from) = (u64::from(side), u64::from(to), u64::from(from));
    // `to` is smaller than `from`, so it fits.
    ((side * to + from / 2) / from).max(1) as u32
}

/// The size a picture is decoded at: the largest with the source's aspect that fits the ask, the
/// source's own size and [`MAX_DECODED_IMAGE_BYTES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// The size to decode at.
    pub sides: Sides,
    /// Whether the width set the scale and the height was rounded.
    pub wide: bool,
}

impl Target {
    /// The target for a picture of size `source`.
    pub fn new(source: ImageHeader, ask: DecodeAsk) -> Target {
        let (width_px, height_px) = (source.width_px(), source.height_px());
        let (max_width_px, max_height_px) = (ask.max_width_px(), ask.max_height_px());
        // Whether the width reaches its limit first.
        let wide = u64::from(width_px) * u64::from(max_height_px)
            >= u64::from(height_px) * u64::from(max_width_px);
        let fitted = if width_px <= max_width_px && height_px <= max_height_px {
            Sides {
                width_px,
                height_px,
            }
        } else if wide {
            Sides {
                width_px: max_width_px,
                height_px: scaled(height_px, max_width_px, width_px),
            }
        } else {
            Sides {
                width_px: scaled(width_px, max_height_px, height_px),
                height_px: max_height_px,
            }
        };
        let target = fitted.within_byte_cap();
        Target {
            sides: target,
            wide,
        }
    }
}
