//! A decoder's checked output.

use std::fmt;

use zeroize::Zeroizing;

use super::{ImageError, MAX_DECODED_IMAGE_BYTES, MAX_IMAGE_SIDE_PX};

/// A decoded picture: premultiplied sRGB-encoded RGBA, 4 bytes a pixel, top row first, without
/// padding. The pixels are wiped when it drops, and `Debug` does not print them.
pub struct DecodedImage {
    width_px: u32,
    height_px: u32,
    opaque: bool,
    pixels: Zeroizing<Vec<u8>>,
}

impl DecodedImage {
    /// Checks and wraps `pixels`. `opaque` says that the decoder found no alpha.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] when a side is 0 or the length is not `width_px × height_px × 4`.
    /// [`ImageError::TooManyPixels`] past [`MAX_IMAGE_SIDE_PX`] or [`MAX_DECODED_IMAGE_BYTES`].
    pub fn new(
        width_px: u32,
        height_px: u32,
        opaque: bool,
        pixels: Zeroizing<Vec<u8>>,
    ) -> Result<DecodedImage, ImageError> {
        let len = checked_len(width_px, height_px)?;
        if pixels.len() != len {
            return Err(ImageError::Malformed);
        }
        Ok(DecodedImage {
            width_px,
            height_px,
            opaque,
            pixels,
        })
    }

    /// The width in px.
    pub fn width_px(&self) -> u32 {
        self.width_px
    }

    /// The height in px.
    pub fn height_px(&self) -> u32 {
        self.height_px
    }

    /// Whether every pixel is fully opaque.
    pub fn is_opaque(&self) -> bool {
        self.opaque
    }

    /// The pixel rows.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// The pixel rows, without a copy. They are still wiped on drop.
    pub fn into_pixels(self) -> Zeroizing<Vec<u8>> {
        self.pixels
    }
}

/// The byte length of a picture with these sides, checked against the limits.
pub(crate) fn checked_len(width_px: u32, height_px: u32) -> Result<usize, ImageError> {
    if width_px == 0 || height_px == 0 {
        return Err(ImageError::Malformed);
    }
    if width_px.max(height_px) > MAX_IMAGE_SIDE_PX {
        return Err(ImageError::TooManyPixels);
    }
    (width_px as usize)
        .checked_mul(height_px as usize)
        .and_then(|px| px.checked_mul(4))
        .filter(|&len| len <= MAX_DECODED_IMAGE_BYTES)
        .ok_or(ImageError::TooManyPixels)
}

impl fmt::Debug for DecodedImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DecodedImage")
            .field("width_px", &self.width_px)
            .field("height_px", &self.height_px)
            .field("opaque", &self.opaque)
            .field("len", &self.pixels.len())
            .finish()
    }
}
