//! The image the reference renders into.

use std::fmt;

use crate::geometry::Size;

/// The panic message when a pixel outside an image is read.
const PIXEL_OUTSIDE: &str = "Image::pixel: the pixel is outside the image";

/// An RGBA8 sRGB image, as the swapchain's `*_SRGB` format holds it: 4 bytes a pixel, rows
/// top to bottom, with no padding. [`render`](super::render) makes one; it is read, not built:
/// a new field may be added. Its `Debug` prints sizes only, so a failed comparison never dumps
/// what was drawn.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The bytes: R, G, B, A of each pixel in row order, `4 * width * height` of them.
    pub pixels: Vec<u8>,
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Image")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("pixels_len", &self.pixels.len())
            .finish()
    }
}

impl Image {
    /// An image of `size` with every pixel `rgba`. The one allocation of a render.
    pub(crate) fn filled(size: Size, rgba: [u8; 4]) -> Self {
        let count = size.w as usize * size.h as usize;
        Self {
            width: size.w,
            height: size.h,
            pixels: rgba.repeat(count),
        }
    }

    pub(crate) fn size(&self) -> Size {
        Size {
            w: self.width,
            h: self.height,
        }
    }

    /// The four bytes (R, G, B, A) of pixel `(x, y)`.
    ///
    /// # Panics
    ///
    /// When `(x, y)` is outside the image: the caller reads pixels it knows exist.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        assert!(x < self.width && y < self.height, "{PIXEL_OUTSIDE}");
        let i = self.offset(x, y);
        [0, 1, 2, 3].map(|c| self.pixels[i + c])
    }

    /// The four bytes of pixel `(x, y)`, to write.
    pub(crate) fn pixel_mut(&mut self, x: u32, y: u32) -> &mut [u8] {
        let i = self.offset(x, y);
        &mut self.pixels[i..i + 4]
    }

    fn offset(&self, x: u32, y: u32) -> usize {
        4 * (y as usize * self.width as usize + x as usize)
    }
}
