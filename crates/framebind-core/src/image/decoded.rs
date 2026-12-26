//! `DecodedImage`: a decoder's checked output.

use std::fmt;

use zeroize::Zeroizing;

use super::{ImageError, MAX_DECODED_IMAGE_BYTES, MAX_IMAGE_SIDE_PX};

/// A decoded picture: premultiplied sRGB-encoded RGBA rows, 4 bytes a pixel with no padding,
/// top row first. The pixels are wiped when it drops. Its `Debug` prints the sides, the
/// opaque flag and the length, never a pixel.
pub struct DecodedImage {
    width_px: u32,
    height_px: u32,
    opaque: bool,
    pixels: Zeroizing<Vec<u8>>,
}

impl DecodedImage {
    /// A picture of `width_px` by `height_px` with `pixels`; `opaque` says the decoder found no
    /// alpha in it. A refused buffer is wiped as it drops.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] when a side is 0 or the length is not
    /// `width_px × height_px × 4`; [`ImageError::TooManyPixels`] when a side is past
    /// [`MAX_IMAGE_SIDE_PX`] or the size is past [`MAX_DECODED_IMAGE_BYTES`].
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

    /// The width, in px.
    pub fn width_px(&self) -> u32 {
        self.width_px
    }

    /// The height, in px.
    pub fn height_px(&self) -> u32 {
        self.height_px
    }

    /// Whether the decoder found no alpha: every pixel is fully opaque.
    pub fn is_opaque(&self) -> bool {
        self.opaque
    }

    /// The pixel rows.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// The pixel rows, moved out with no copy; they stay wiped on drop.
    pub fn into_pixels(self) -> Zeroizing<Vec<u8>> {
        self.pixels
    }
}

/// The byte length of a picture of `width_px` by `height_px`, 4 bytes a pixel: the checks of
/// [`DecodedImage::new`] on the sides, which `from_rgba`'s pixels meet too.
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
