//! The ports through which pictures reach the platform, the image error, and the limits every
//! picture source is held to.
//!
//! Core decodes and reads nothing itself (guideline 24 of `AGENTS.md`): a host installs an
//! [`ImageDecoder`], an [`AssetReader`] and a [`FileReader`] on the app
//! ([`App::set_image_decoder`](crate::App::set_image_decoder),
//! [`App::set_asset_reader`](crate::App::set_asset_reader),
//! [`App::set_file_reader`](crate::App::set_file_reader)). The ports are `Send + Sync`, so they
//! can run off the UI thread, and each call takes a [`CancelToken`] that ends it early with
//! [`ImageError::Cancelled`].
//!
//! Every picture is user content: encoded bytes and decoded pixels are held in [`Zeroizing`]
//! buffers, which are wiped when they drop, and no `Debug` or `Display` here prints a pixel, an
//! encoded byte or a path. `Debug` prints sides and lengths only.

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

/// The wiping buffer the ports hand bytes over in, so a host or a test needs no `zeroize`
/// dependency of its own to implement them.
pub use zeroize::Zeroizing;

/// The most bytes of one encoded picture: 32 MiB. The image cache reads an asset or a file with
/// it as the readers' cap, and refuses a loader's result past it [`ImageError::TooLarge`],
/// wiped.
pub const MAX_ENCODED_IMAGE_BYTES: usize = 32 << 20;

/// The longest side a picture's header may declare: 32,768 px. A longer one is refused
/// [`ImageError::TooManyPixels`] before any pixel buffer is made.
pub const MAX_SOURCE_SIDE_PX: u32 = 32_768;

/// The most pixels a picture's header may declare: 108,000,000. More are refused
/// [`ImageError::TooManyPixels`] before any pixel buffer is made.
pub const MAX_SOURCE_PIXELS: u64 = 108_000_000;

/// The source pixels above which a decode is large: 16,777,216 (16 MP). The image cache decodes
/// such a source only while it holds its one large-decode permit, so at most one large decode
/// runs at a time; a second waits for the permit on its pool thread.
pub const LARGE_DECODE_PIXELS: u64 = 16_777_216;

/// The most bytes of one decoded picture: 16 MiB. A [`DecodedImage`] past it is refused
/// [`ImageError::TooManyPixels`].
pub const MAX_DECODED_IMAGE_BYTES: usize = 16 << 20;

/// The longest side of a decoded picture and of a [`DecodeAsk`]: 4,096 px. A
/// [`DecodedImage`] past it is refused [`ImageError::TooManyPixels`]; a [`DecodeAsk`] is
/// clamped to it.
pub const MAX_IMAGE_SIDE_PX: u32 = 4_096;

/// The step a drawn size is rounded up to before it is asked of a decoder: 64 px, so a picture
/// drawn a few pixels larger or smaller decodes once.
pub const IMAGE_SIZE_STEP_PX: u32 = 64;

/// The most bytes of an [`AssetPath`]: 1,024. A longer path is refused
/// [`ImageError::TooLarge`].
pub const MAX_ASSET_PATH_BYTES: usize = 1_024;

/// The most bytes of a [`FilePath`]: 4,096. A longer path is refused [`ImageError::TooLarge`].
pub const MAX_FILE_PATH_BYTES: usize = 4_096;

/// The most image cache entries, in every state (waiting, decoding, decoded, on the GPU, lost,
/// failed): 512. A new entry past it first evicts the least recently drawn entry not drawn in
/// the last two frames, failed and lost ones first; with none to evict it is not made, its
/// picture fails [`ImageError::CacheFull`] and one `ImagesOverBudget` warning counts.
pub const MAX_IMAGE_ENTRIES: usize = 512;

/// The threads of the image cache's own pool, `framebind-image`: 2. It decodes beside the app's
/// [`spawn`](crate::spawn) pool, never in it, so a slow loader leaves the app's work alone. A
/// job starts only when it has a place in the cache's result queue, which holds this many, so
/// a finished job's delivery is never refused.
pub const MAX_IMAGE_DECODE_THREADS: usize = 2;

/// The most entries waiting for a decode job: 64, taken newest first. A job is queued only for
/// an entry drawn in the last two frames. At the bound a new one replaces the oldest waiting
/// one not drawn in this frame, which waits with no job until it is drawn again; when all were
/// drawn in this frame the new one waits with no job and is queued when a job ends.
pub const MAX_PENDING_IMAGES: usize = 64;

/// The most decoded pixel bytes the image cache holds: 32 MiB, waiting for upload or on the
/// GPU, each picture counted once. Past it the least recently drawn pictures not drawn in the
/// last two frames are evicted; when every picture left is shown, a new picture fails
/// [`ImageError::CacheFull`] and one `ImagesOverBudget` warning counts. That failure passes:
/// the picture decodes again at a later draw once room was freed since, or once the pictures no
/// longer shown hold enough to make room.
pub const MAX_IMAGE_CACHE_BYTES: usize = 32 << 20;

/// The most pictures on the GPU at once: 128, one renderer slot each. Past it the least
/// recently drawn picture not drawn in the last two frames gives up its slot; when every
/// picture on the GPU is shown, a new picture fails [`ImageError::CacheFull`] and one
/// `ImagesOverBudget` warning counts, and decodes again as at [`MAX_IMAGE_CACHE_BYTES`].
pub const MAX_IMAGES: usize = 128;

/// The most pixel bytes the image cache uploads in one frame: 8 MiB. The rest waits for the next
/// frame, which is wanted; a picture larger than the bound goes alone in a frame.
pub const MAX_IMAGE_UPLOAD_BYTES: usize = 8 << 20;

/// The most encoded bytes the image cache keeps while
/// [`App::set_keep_pictures_in_background`](crate::App::set_keep_pictures_in_background) is on:
/// 32 MiB, so a picture lost with its texture decodes again from memory. Past it the least
/// recently drawn picture's bytes are dropped, wiped. A lock drops them all.
pub const MAX_KEPT_ENCODED_BYTES: usize = 32 << 20;

/// The most bytes of an image loader's key: 8,192. A longer key is refused
/// [`ImageError::TooLarge`] when the source is made.
pub const MAX_IMAGE_KEY_BYTES: usize = 8_192;

// The cache's slots are the renderer's, and every create it queues fits the renderer's bound
// on waiting creates.
const _: () = assert!(MAX_IMAGES == framebind_render::backend::MAX_PICTURE_TEXTURES as usize);
const _: () =
    assert!(MAX_IMAGE_CACHE_BYTES <= framebind_render::backend::MAX_PENDING_PICTURE_BYTES);

/// Decodes encoded pictures (PNG, JPEG and what else the platform reads) into premultiplied
/// sRGB-encoded RGBA. A host installs one with
/// [`App::set_image_decoder`](crate::App::set_image_decoder).
///
/// Both calls get the same encoded bytes; each checks the header itself, since the calls are
/// separate. A decoder never logs the bytes, and wipes every buffer of its own that held them.
///
/// Each call takes the job's [`CancelToken`]: the decoder checks it between its steps and
/// answers [`ImageError::Cancelled`] once it is cancelled, wiping what it made. A platform
/// call in progress runs to its end; its result is then wiped.
pub trait ImageDecoder: Send + Sync {
    /// The upright sides the picture's header declares, read without decoding a pixel, so a
    /// large source can be held back before its decode starts.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooManyPixels`] when a side is past [`MAX_SOURCE_SIDE_PX`] or the sides
    /// make more than [`MAX_SOURCE_PIXELS`]; [`ImageError::Malformed`] or
    /// [`ImageError::Unsupported`] when the header cannot be read; [`ImageError::Platform`]
    /// for the platform's own failure; [`ImageError::Cancelled`] when `cancel` is cancelled.
    fn header(&self, encoded: &[u8], cancel: &CancelToken) -> Result<ImageHeader, ImageError>;

    /// The picture decoded at most at `ask`'s sides, scaled down to fit them with its aspect
    /// kept, and never up past the source's own sides.
    ///
    /// # Errors
    ///
    /// The errors of [`header`](Self::header), and [`ImageError::TooManyPixels`] when the
    /// result cannot fit [`MAX_DECODED_IMAGE_BYTES`]. A partial decode is refused, never
    /// returned.
    fn decode(
        &self,
        encoded: &[u8],
        ask: DecodeAsk,
        cancel: &CancelToken,
    ) -> Result<DecodedImage, ImageError>;
}

/// Reads the app's own assets (the APK's `assets/` folder, an Apple bundle's assets, the folder
/// of a Linux or Windows program). A host installs one with
/// [`App::set_asset_reader`](crate::App::set_asset_reader).
pub trait AssetReader: Send + Sync {
    /// The asset's bytes, at most `max_bytes` of them. The reader checks `cancel` between its
    /// steps, as [`ImageDecoder`] does.
    ///
    /// # Errors
    ///
    /// [`ImageError::NotFound`] when there is no such asset; [`ImageError::TooLarge`] when it
    /// holds more than `max_bytes`, found before it is read whole; [`ImageError::Io`] when the
    /// read fails; [`ImageError::Cancelled`] when `cancel` is cancelled.
    fn read(
        &self,
        path: &AssetPath,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError>;
}

/// Reads a file the app names by its absolute path. A host installs one with
/// [`App::set_file_reader`](crate::App::set_file_reader); it opens the file so that a FIFO or a
/// device cannot block it, and reads regular files only.
pub trait FileReader: Send + Sync {
    /// The file's bytes, at most `max_bytes` of them. The reader checks `cancel` between its
    /// steps, as [`ImageDecoder`] does.
    ///
    /// # Errors
    ///
    /// [`ImageError::NotFound`] when there is no such file; [`ImageError::TooLarge`] when it
    /// holds more than `max_bytes`, found before it is read whole; [`ImageError::Io`] when it
    /// is not a regular file or the read fails; [`ImageError::Cancelled`] when `cancel` is
    /// cancelled.
    fn read(
        &self,
        path: &FilePath,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError>;
}

/// The sides a decoder is asked to decode at most at, in physical pixels: the drawn size,
/// each side within 1 to [`MAX_IMAGE_SIDE_PX`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DecodeAsk {
    max_width_px: u32,
    max_height_px: u32,
}

impl DecodeAsk {
    /// An ask of at most `max_width_px` by `max_height_px`, each side clamped to 1 to
    /// [`MAX_IMAGE_SIDE_PX`].
    pub const fn new(max_width_px: u32, max_height_px: u32) -> DecodeAsk {
        DecodeAsk {
            max_width_px: clamp_side(max_width_px),
            max_height_px: clamp_side(max_height_px),
        }
    }

    /// The widest the decoded picture may be, in px.
    pub const fn max_width_px(&self) -> u32 {
        self.max_width_px
    }

    /// The tallest the decoded picture may be, in px.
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

/// The upright sides a picture's header declares, checked against [`MAX_SOURCE_SIDE_PX`] and
/// [`MAX_SOURCE_PIXELS`] when made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImageHeader {
    width_px: u32,
    height_px: u32,
}

impl ImageHeader {
    /// A header of `width_px` by `height_px`.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] when a side is 0; [`ImageError::TooManyPixels`] when a side is
    /// past [`MAX_SOURCE_SIDE_PX`] or the sides make more than [`MAX_SOURCE_PIXELS`].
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

    /// The upright width, in px.
    pub const fn width_px(&self) -> u32 {
        self.width_px
    }

    /// The upright height, in px.
    pub const fn height_px(&self) -> u32 {
        self.height_px
    }

    /// The source's pixels, width times height.
    pub const fn pixels(&self) -> u64 {
        self.width_px as u64 * self.height_px as u64
    }
}
