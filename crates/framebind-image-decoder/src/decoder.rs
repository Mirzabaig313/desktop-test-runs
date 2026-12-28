//! The steps of a decode: check the container, read the format's header, reserve the memory, then
//! decode row by row into the canvas.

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

/// Decodes PNG, JPEG, WebP and the first frame of a GIF.
///
/// The Linux and Windows hosts install it with
/// [`App::set_image_decoder`](framebind_core::App::set_image_decoder). It is
/// [outside the version promise](crate#what-is-promised). One decoder serves every thread and
/// keeps nothing between pictures.
///
/// Decodes that need more than 64 MiB run one at a time. The next one waits until its own 10 s are
/// over or it is cancelled.
///
/// Errors beyond those of the trait:
///
/// - [`ImageError::Unsupported`] for every other format, and for a JPEG with lossless or arithmetic
///   coding or with 12 bits a sample.
/// - [`ImageError::TooManyPixels`] for a decode that would need more than 256 MiB or takes more
///   than 10 s. Also for a lossy WebP that could take more than about 1 s, because its decode
///   cannot be stopped: 12 megapixels past 7.4 MB, 24 past 3.9 MB, and anything past 37 megapixels.
/// - [`ImageError::Malformed`] when a decoding package panics.
///
/// The decoded picture and the pixel buffers of this crate are wiped when they drop. The decoding
/// packages have buffers of their own, which are wiped only if the app's allocator wipes what it
/// frees, as `ZeroOnFree` does.
pub struct RustDecoder {
    limits: Limits,
    large: LargeWork,
}

impl RustDecoder {
    /// A decoder with the limits above.
    pub const fn new() -> RustDecoder {
        RustDecoder {
            limits: Limits::SHIPPED,
            large: LargeWork::new(),
        }
    }

    #[cfg(test)]
    pub(crate) const fn with_limits(limits: Limits) -> RustDecoder {
        RustDecoder {
            limits,
            large: LargeWork::new(),
        }
    }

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

/// Decodes `encoded` as `format` without checking the container or catching a panic. A picture of
/// more than `most_pixels` is opened but not drawn.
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

/// Answers a panic in `step` as a malformed file.
fn no_panic<T>(step: impl FnOnce() -> Result<T, ImageError>) -> Result<T, ImageError> {
    catch_unwind(AssertUnwindSafe(step)).unwrap_or_else(|payload| {
        drop_panic_payload(payload);
        Err(ImageError::Malformed)
    })
}

enum Picture<'a> {
    Png(PngFile<'a>),
    /// Boxed because the package's decoder takes some KB.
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

    /// The upright sides, checked against the limits for a source picture.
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

    /// The upright pixels, and whether all are opaque. `scaled` is the target before the turn.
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
