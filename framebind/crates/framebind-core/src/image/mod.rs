//! The ports through which pictures reach the platform, and the limits of every picture source.
//!
//! The core reads and decodes nothing itself. A host installs an [`ImageDecoder`], an
//! [`AssetReader`] and a [`FileReader`] ([`App::set_image_decoder`](crate::App::set_image_decoder),
//! [`App::set_asset_reader`](crate::App::set_asset_reader),
//! [`App::set_file_reader`](crate::App::set_file_reader)). They run off the UI thread, and a
//! [`CancelToken`] ends each call early.
//!
//! Pictures are user content. Encoded bytes and pixels are wiped when they drop, and no `Debug` or
//! `Display` prints them or a path.

pub(crate) mod cache;
mod decoded;
mod error;
mod path;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;

pub use cache::ImageStats;
pub use decoded::DecodedImage;
pub use error::ImageError;
pub use path::{AssetPath, FilePath};

use crate::plugin::CancelToken;

/// The buffer that the ports return bytes in. It is wiped when it drops.
pub use zeroize::Zeroizing;

/// The most bytes of an encoded picture: 32 MiB. A larger one fails with [`ImageError::TooLarge`].
pub const MAX_ENCODED_IMAGE_BYTES: usize = 32 << 20;

/// The longest side that a picture's header may declare, in px. A larger picture fails with
/// [`ImageError::TooManyPixels`] before any pixel buffer is made.
pub const MAX_SOURCE_SIDE_PX: u32 = 32_768;

/// The most pixels that a picture's header may declare. A larger picture fails with
/// [`ImageError::TooManyPixels`] before any pixel buffer is made.
pub const MAX_SOURCE_PIXELS: u64 = 108_000_000;

/// The image cache decodes sources with more pixels than this one at a time.
pub const LARGE_DECODE_PIXELS: u64 = 16_777_216;

/// The most bytes of a decoded picture: 16 MiB. A larger one fails with
/// [`ImageError::TooManyPixels`].
pub const MAX_DECODED_IMAGE_BYTES: usize = 16 << 20;

/// The longest side of a decoded picture and of a [`DecodeAsk`], in px.
pub const MAX_IMAGE_SIDE_PX: u32 = 4_096;

/// The drawn size is rounded up to a multiple of this many px before it is asked of a decoder, so a
/// picture drawn a little larger is not decoded again.
pub const IMAGE_SIZE_STEP_PX: u32 = 64;

/// The most bytes of an [`AssetPath`].
pub const MAX_ASSET_PATH_BYTES: usize = 1_024;

/// The most bytes of a [`FilePath`].
pub const MAX_FILE_PATH_BYTES: usize = 4_096;

/// The most entries of the image cache, in any state. A new entry past it replaces the least
/// recently drawn one that is not on the screen, failed ones first. When all are on the screen, the
/// new picture fails with [`ImageError::CacheFull`], and an `ImagesOverBudget` warning is counted.
pub const MAX_IMAGE_ENTRIES: usize = 512;

/// The threads of the image cache's own pool. They are apart from those of [`spawn`](crate::spawn),
/// so a slow loader does not hold up the app's work.
pub const MAX_IMAGE_DECODE_THREADS: usize = 2;

/// The most entries that wait for a decode job. The newest is taken first. A new one past the limit
/// replaces the oldest that was not drawn in this frame, or waits until a job ends when all were.
pub const MAX_PENDING_IMAGES: usize = 64;

/// The most bytes of decoded pixels that the image cache holds, waiting for the upload or on the
/// GPU: 32 MiB. Past it, the least recently drawn pictures that are not on the screen are evicted.
/// When all are on the screen, a new picture fails with [`ImageError::CacheFull`], and an
/// `ImagesOverBudget` warning is counted. It is decoded at a later draw, once there is room.
pub const MAX_IMAGE_CACHE_BYTES: usize = 32 << 20;

/// The most pictures on the GPU. Past it the cache evicts and fails as at
/// [`MAX_IMAGE_CACHE_BYTES`].
pub const MAX_IMAGES: usize = 128;

/// The most bytes of pixels uploaded in one frame: 8 MiB. The rest waits for the next frame. A
/// picture larger than this goes alone in a frame.
pub const MAX_IMAGE_UPLOAD_BYTES: usize = 8 << 20;

/// The most encoded bytes kept while
/// [`App::set_keep_pictures_in_background`](crate::App::set_keep_pictures_in_background) is on: 32
/// MiB. They let a picture that lost its texture decode again without a read. Past it, the bytes of
/// the least recently drawn picture are dropped. A lock drops them all.
pub const MAX_KEPT_ENCODED_BYTES: usize = 32 << 20;

/// The most bytes of an image loader's key. A longer one fails with [`ImageError::TooLarge`].
pub const MAX_IMAGE_KEY_BYTES: usize = 8_192;

// The renderer has a slot for each picture and room for every queued upload.
const _: () = assert!(MAX_IMAGES == framebind_render::backend::MAX_PICTURE_TEXTURES as usize);
const _: () =
    assert!(MAX_IMAGE_CACHE_BYTES <= framebind_render::backend::MAX_PENDING_PICTURE_BYTES);

/// Decodes encoded pictures (PNG, JPEG and whatever else the platform reads) into premultiplied
/// sRGB-encoded RGBA. A host installs one with
/// [`App::set_image_decoder`](crate::App::set_image_decoder).
///
/// The two calls are separate, so each has to check the header itself. A decoder never logs the
/// bytes and wipes its own buffers that held them. It checks the [`CancelToken`] between its steps
/// and returns [`ImageError::Cancelled`] once it is cancelled.
pub trait ImageDecoder: Send + Sync {
    /// Reads the upright sides from the picture's header, without decoding a pixel.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooManyPixels`] past [`MAX_SOURCE_SIDE_PX`] or [`MAX_SOURCE_PIXELS`].
    /// [`ImageError::Malformed`] or [`ImageError::Unsupported`] when the header cannot be read.
    /// [`ImageError::Platform`] when the platform fails, and [`ImageError::Cancelled`].
    fn header(&self, encoded: &[u8], cancel: &CancelToken) -> Result<ImageHeader, ImageError>;

    /// Decodes the picture scaled down to fit `ask`, with its aspect kept. It is never scaled up.
    ///
    /// # Errors
    ///
    /// Those of [`header`](Self::header), and [`ImageError::TooManyPixels`] when the result is over
    /// [`MAX_DECODED_IMAGE_BYTES`]. A partial decode is an error too.
    fn decode(
        &self,
        encoded: &[u8],
        ask: DecodeAsk,
        cancel: &CancelToken,
    ) -> Result<DecodedImage, ImageError>;
}

/// Reads the assets that come with the app: the APK's `assets/` folder, an Apple bundle's assets,
/// or the folder of a Linux or Windows program. A host installs one with
/// [`App::set_asset_reader`](crate::App::set_asset_reader).
pub trait AssetReader: Send + Sync {
    /// Reads an asset of at most `max_bytes`, checking `cancel` between its steps.
    ///
    /// # Errors
    ///
    /// [`ImageError::NotFound`] when there is no such asset. [`ImageError::TooLarge`] past
    /// `max_bytes`, found before all of it is read. [`ImageError::Io`] when the read fails, and
    /// [`ImageError::Cancelled`].
    fn read(
        &self,
        path: &AssetPath,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError>;
}

/// Reads a file by its absolute path. A host installs one with
/// [`App::set_file_reader`](crate::App::set_file_reader). It reads regular files only, and opens
/// them so that a FIFO or a device cannot block it.
pub trait FileReader: Send + Sync {
    /// Reads a file of at most `max_bytes`, checking `cancel` between its steps.
    ///
    /// # Errors
    ///
    /// [`ImageError::NotFound`] when there is no such file. [`ImageError::TooLarge`] past
    /// `max_bytes`, found before all of it is read. [`ImageError::Io`] when it is not a regular
    /// file or the read fails, and [`ImageError::Cancelled`].
    fn read(
        &self,
        path: &FilePath,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError>;
}

/// The largest size that a decoder should return, in physical px.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DecodeAsk {
    max_width_px: u32,
    max_height_px: u32,
}

impl DecodeAsk {
    /// Clamps each side to 1..=[`MAX_IMAGE_SIDE_PX`].
    pub const fn new(max_width_px: u32, max_height_px: u32) -> DecodeAsk {
        DecodeAsk {
            max_width_px: clamp_side(max_width_px),
            max_height_px: clamp_side(max_height_px),
        }
    }

    /// The largest width, in px.
    pub const fn max_width_px(&self) -> u32 {
        self.max_width_px
    }

    /// The largest height, in px.
    pub const fn max_height_px(&self) -> u32 {
        self.max_height_px
    }
}

const fn clamp_side(side_px: u32) -> u32 {
    if side_px == 0 {
        1
    } else if side_px > MAX_IMAGE_SIDE_PX {
        MAX_IMAGE_SIDE_PX
    } else {
        side_px
    }
}

/// The upright sides that a picture's header declares, checked against [`MAX_SOURCE_SIDE_PX`] and
/// [`MAX_SOURCE_PIXELS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImageHeader {
    width_px: u32,
    height_px: u32,
}

impl ImageHeader {
    /// Checks the sides.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] when a side is 0. [`ImageError::TooManyPixels`] past
    /// [`MAX_SOURCE_SIDE_PX`] or [`MAX_SOURCE_PIXELS`].
    pub fn new(width_px: u32, height_px: u32) -> Result<ImageHeader, ImageError> {
        if width_px == 0 || height_px == 0 {
            return Err(ImageError::Malformed);
        }
        let header = ImageHeader {
            width_px,
            height_px,
        };
        let long_side = width_px.max(height_px);
        if long_side > MAX_SOURCE_SIDE_PX || header.pixels() > MAX_SOURCE_PIXELS {
            return Err(ImageError::TooManyPixels);
        }
        Ok(header)
    }

    /// The width in px.
    pub const fn width_px(&self) -> u32 {
        self.width_px
    }

    /// The height in px.
    pub const fn height_px(&self) -> u32 {
        self.height_px
    }

    /// Width times height.
    pub const fn pixels(&self) -> u64 {
        self.width_px as u64 * self.height_px as u64
    }
}
