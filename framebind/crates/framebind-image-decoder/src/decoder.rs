//! `RustDecoder`: the picture decoder the Linux and Windows hosts install.
//!
//! One decode runs on the calling thread (a pool thread of the image cache) and keeps nothing once
//! it returns. The steps, for a header and for a decode alike:
//!
//! 1. The container walk that the Apple host's decoder uses too
//!    (`framebind_host::picture_format`): it names the format, and refuses a file whose own lengths
//!    pass its end or that lacks its end mark. HEIF, AVIF and BMP end here as unsupported.
//! 2. The format's header, with the sides checked against the caps of a source.
//! 3. For a decode, the memory it may take, worked out from the header and refused past
//!    `MAX_DECODE_WORK_BYTES` before the buffers are made. A lossless WebP's is worked out from its
//!    data.
//! 4. The decode, row by row into the canvas, which scales, converts, premultiplies and turns.
//!
//! The packages are not trusted to end or to return: every step asks the budget, and a panic is
//! caught here and answered as a malformed file. Their errors carry messages, which are dropped
//! where they arise.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_core::image::{
    DecodeAsk, DecodedImage, ImageDecoder, ImageError, ImageHeader, MAX_ENCODED_IMAGE_BYTES,
    Zeroizing,
};
use framebind_core::plugin::CancelToken;
use framebind_host::picture_format::{Format, check_whole};
use framebind_host::picture_size::Target;
use framebind_text::unwind::drop_panic_payload;

use crate::budget::{Budget, LargeWork, Limits};
use crate::gif::GifFile;
use crate::jpeg::JpegFile;
use crate::orientation::Orientation;
use crate::png::PngFile;
use crate::webp::WebPFile;

/// Decodes PNG, JPEG, WebP and the first frame of a GIF, in Rust, on any system.
///
/// For the Linux and Windows hosts, which install it with
/// [`App::set_image_decoder`](framebind_core::App::set_image_decoder), and
/// [outside the version promise](crate#what-is-promised). One serves every thread, and keeps
/// nothing of a picture. It reads no file, writes none, starts no other process and logs nothing.
///
/// Of the decodes that hold more than 64 MiB one runs at a time. The next one waits for it, at most
/// until its own 10 s are over or it is cancelled.
///
/// What it answers beyond what the port says:
///
/// - [`ImageError::Unsupported`] for every other format, HEIF, AVIF and BMP among them, and for a
///   JPEG with lossless or arithmetic coding or with 12 bits a sample.
/// - [`ImageError::TooManyPixels`] for a picture whose decode would hold more than 256 MiB, before
///   it is decoded, and for one that takes more than 10 s. Also, before it is decoded, for a lossy
///   WebP that could take more than about 1 s, since nothing can end that decode early: one of 12
///   megapixels past 7.4 MB, one of 24 past 3.9 MB, and every one past 37 megapixels.
/// - [`ImageError::Malformed`] when a package panics on a file.
///
/// The encoded bytes are the caller's and are only read. The decoded picture and every buffer this
/// crate makes for pixels are wiped as they drop. The packages keep buffers of their own (a row, a
/// plane, coefficients, unpacked data), which are wiped only where the app's allocator wipes what
/// it frees, as `ZeroOnFree` does.
pub struct RustDecoder {
    limits: Limits,
    large: LargeWork,
}

impl RustDecoder {
    /// The decoder.
    pub const fn new() -> RustDecoder {
        RustDecoder {
            limits: Limits::SHIPPED,
            large: LargeWork::new(),
        }
    }

    /// A decoder held to other limits.
    #[cfg(test)]
    pub(crate) const fn with_limits(limits: Limits) -> RustDecoder {
        RustDecoder {
            limits,
            large: LargeWork::new(),
        }
    }

    /// The budget of a decode that starts now.
    pub(crate) fn budget(&self, cancel: &CancelToken) -> Budget<'_> {
        Budget::new(self.limits, cancel, &self.large)
    }
}

impl Default for RustDecoder {
    fn default() -> RustDecoder {
        RustDecoder::new()
    }
}

impl fmt::Debug for RustDecoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RustDecoder")
    }
}

impl ImageDecoder for RustDecoder {
    fn header(&self, encoded: &[u8], cancel: &CancelToken) -> Result<ImageHeader, ImageError> {
        let budget = self.budget(cancel);
        no_panic(|| Picture::open(encoded, &budget)?.header())
    }

    fn decode(
        &self,
        encoded: &[u8],
        ask: DecodeAsk,
        cancel: &CancelToken,
    ) -> Result<DecodedImage, ImageError> {
        let budget = self.budget(cancel);
        no_panic(|| decode_picture(Picture::open(encoded, &budget)?, ask, &budget))
    }
}

/// `picture` at most at `ask`'s sides.
fn decode_picture(
    picture: Picture<'_>,
    ask: DecodeAsk,
    budget: &Budget,
) -> Result<DecodedImage, ImageError> {
    let target = Target::new(picture.header()?, ask).sides;
    let (width_px, height_px) = (target.width_px(), target.height_px());
    let scaled = picture.orientation().turned_sides((width_px, height_px));
    let (pixels, opaque) = picture.decode(scaled, budget)?;
    budget.check()?;
    DecodedImage::new(width_px, height_px, opaque, pixels)
}

/// The header and the picture of a file taken as `format`, with no walk of its container and no
/// catch of a panic: more than a file from outside can reach. A picture of more than `most_pixels`
/// is opened and not drawn.
#[cfg(fuzzing)]
pub(crate) fn decode_as(
    format: Format,
    encoded: &[u8],
    ask: DecodeAsk,
    most_pixels: u64,
    budget: &Budget,
) -> Result<(ImageHeader, DecodedImage), ImageError> {
    let picture = Picture::open_as(format, encoded, budget)?;
    let header = picture.header()?;
    if header.pixels() > most_pixels {
        return Err(ImageError::TooManyPixels);
    }
    Ok((header, decode_picture(picture, ask, budget)?))
}

/// Runs `step` and answers a panic in it as a malformed file. The step owns what it made and lends
/// nothing that is changed, so nothing half done is left behind.
fn no_panic<T>(step: impl FnOnce() -> Result<T, ImageError>) -> Result<T, ImageError> {
    catch_unwind(AssertUnwindSafe(step)).unwrap_or_else(|payload| {
        drop_panic_payload(payload);
        Err(ImageError::Malformed)
    })
}

/// A file whose header was read, by its format.
enum Picture<'a> {
    Png(PngFile<'a>),
    /// Boxed: the package's decoder is some KB, the others a few words.
    Jpeg(Box<JpegFile<'a>>),
    WebP(WebPFile<'a>),
    Gif(GifFile<'a>),
}

impl<'a> Picture<'a> {
    fn open(encoded: &'a [u8], budget: &Budget) -> Result<Picture<'a>, ImageError> {
        budget.check()?;
        if encoded.is_empty() {
            return Err(ImageError::Malformed);
        }
        if encoded.len() > MAX_ENCODED_IMAGE_BYTES {
            return Err(ImageError::TooLarge);
        }
        Picture::open_as(check_whole(encoded)?, encoded, budget)
    }

    /// Reads the header of a file of `format`.
    fn open_as(
        format: Format,
        encoded: &'a [u8],
        budget: &Budget,
    ) -> Result<Picture<'a>, ImageError> {
        Ok(match format {
            Format::Png => Picture::Png(PngFile::open(encoded)?),
            Format::Jpeg => Picture::Jpeg(Box::new(JpegFile::open(encoded, budget)?)),
            Format::WebP => Picture::WebP(WebPFile::open(encoded)?),
            Format::Gif => Picture::Gif(GifFile::open(encoded)?),
            Format::Boxes | Format::Bmp => return Err(ImageError::Unsupported),
        })
    }

    fn orientation(&self) -> Orientation {
        match self {
            Picture::Png(file) => file.orientation(),
            Picture::Jpeg(file) => file.orientation(),
            Picture::WebP(file) => file.orientation(),
            Picture::Gif(_) => Orientation::UPRIGHT,
        }
    }

    /// The upright sides, checked against the caps of a source.
    fn header(&self) -> Result<ImageHeader, ImageError> {
        let stored = match self {
            Picture::Png(file) => file.stored_sides(),
            Picture::Jpeg(file) => file.stored_sides(),
            Picture::WebP(file) => file.stored_sides(),
            Picture::Gif(file) => file.stored_sides(),
        };
        let (width_px, height_px) = self.orientation().turned_sides(stored);
        ImageHeader::new(width_px, height_px)
    }

    /// The upright pixels of the picture scaled to `scaled`, the target's sides before the turn,
    /// and whether each is opaque. The caller has checked the header.
    fn decode(
        self,
        scaled: (u32, u32),
        budget: &Budget,
    ) -> Result<(Zeroizing<Vec<u8>>, bool), ImageError> {
        match self {
            Picture::Png(file) => file.decode(scaled, budget),
            Picture::Jpeg(file) => file.decode(scaled, budget),
            Picture::WebP(file) => file.decode(scaled, budget),
            Picture::Gif(file) => file.decode(scaled, budget),
        }
    }
}
