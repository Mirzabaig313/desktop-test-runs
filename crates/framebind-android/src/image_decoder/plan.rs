//! The pure half of a decode: the checks of what the platform answers, the size to decode at
//! and the meaning of each result code. It calls nothing of the platform and allocates
//! nothing, so the build machine tests it and the fuzz target `image_plan` feeds it.
//!
//! A picture's header is hostile input, and so is every number the platform derives from it:
//! the sides, a sampled size and the row stride are each checked here before a buffer is made.

use framebind_core::image::{
    DecodeAsk, IMAGE_SIZE_STEP_PX, ImageError, ImageHeader, MAX_DECODED_IMAGE_BYTES,
};

// `AImageDecoder`'s result codes (`imagedecoder.h:75-130`), declared here so that the table
// below builds on every target; `platform.rs` checks each against `ndk-sys`'s.
pub(super) const SUCCESS: i32 = 0;
pub(super) const INCOMPLETE: i32 = -1;
pub(super) const ERROR: i32 = -2;
pub(super) const INVALID_CONVERSION: i32 = -3;
pub(super) const INVALID_SCALE: i32 = -4;
pub(super) const BAD_PARAMETER: i32 = -5;
pub(super) const INVALID_INPUT: i32 = -6;
pub(super) const SEEK_ERROR: i32 = -7;
pub(super) const INTERNAL_ERROR: i32 = -8;
pub(super) const UNSUPPORTED_FORMAT: i32 = -9;
pub(super) const FINISHED: i32 = -10;
pub(super) const INVALID_STATE: i32 = -11;

/// The alpha flags of a picture whose header declares no alpha
/// (`ANDROID_BITMAP_FLAGS_ALPHA_OPAQUE`).
pub(super) const ALPHA_OPAQUE: i32 = 1;

/// The bytes of one `RGBA_8888` pixel.
const PIXEL_BYTES: usize = 4;

/// The most pixels of one decoded picture.
const MAX_DECODED_PIXELS: u64 = (MAX_DECODED_IMAGE_BYTES / PIXEL_BYTES) as u64;

/// A sampled size is close to its target when no side is short of it by more than one part in
/// this many: a smaller picture is drawn scaled up, and looks soft.
const SHORTFALL_DIVISOR: u32 = 8;

/// Why creating a decoder or decoding with it failed. Every code the header does not name is a
/// failure too. The header's other codes (a conversion, a scale, a parameter, a seek, an
/// animation's state) have no cause in a decode from a buffer, so the file is blamed.
pub(super) fn failure(code: i32) -> ImageError {
    match code {
        UNSUPPORTED_FORMAT => ImageError::Unsupported,
        INTERNAL_ERROR => ImageError::Platform,
        _ => ImageError::Malformed,
    }
}

/// The result of creating a decoder or decoding with it.
///
/// # Errors
///
/// [`failure`]'s error for every code but success: a partial decode (`INCOMPLETE`, `ERROR`)
/// leaves its missing lines transparent, so it is refused.
pub(crate) fn check_result(code: i32) -> Result<(), ImageError> {
    if code == SUCCESS {
        Ok(())
    } else {
        Err(failure(code))
    }
}

/// The result of a call that only sets or reads an option of an open decoder.
///
/// # Errors
///
/// [`ImageError::Platform`] for every code but success: the options are the framework's own
/// and the same for every picture, so a refusal is the platform's, not the file's.
pub(super) fn check_option(code: i32) -> Result<(), ImageError> {
    if code == SUCCESS {
        Ok(())
    } else {
        Err(ImageError::Platform)
    }
}

/// The picture's upright `(width, height)` as the platform read it, checked against the caps
/// of a source.
///
/// # Errors
///
/// [`ImageError::Malformed`] for a side of 0 or less; [`ImageHeader::new`]'s for the caps.
pub(crate) fn read_header((width, height): (i32, i32)) -> Result<ImageHeader, ImageError> {
    let side = |px: i32| u32::try_from(px).map_err(|_| ImageError::Malformed);
    ImageHeader::new(side(width)?, side(height)?)
}

/// The sides to decode at, in px, each 1 or more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sides {
    width_px: u32,
    height_px: u32,
}

impl Sides {
    pub(crate) fn width_px(self) -> u32 {
        self.width_px
    }

    pub(crate) fn height_px(self) -> u32 {
        self.height_px
    }

    /// These sides shrunk, with their aspect kept, until they hold at most
    /// [`MAX_DECODED_PIXELS`].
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

/// `side` of a picture whose other side `from` becomes `to`, which is smaller: rounded to the
/// nearest px, at least 1.
fn scaled(side: u32, to: u32, from: u32) -> u32 {
    let (side, to, from) = (u64::from(side), u64::from(to), u64::from(from));
    // At most `side`, so it fits.
    ((side * to + from / 2) / from).max(1) as u32
}

/// The size one picture is decoded at: the largest with the source's aspect that fits the ask,
/// the source's own sides and [`MAX_DECODED_IMAGE_BYTES`].
pub(crate) struct Plan {
    source: ImageHeader,
    ask: DecodeAsk,
    target: Sides,
    sample: i32,
}

impl Plan {
    pub(crate) fn new(source: ImageHeader, ask: DecodeAsk) -> Plan {
        let (width_px, height_px) = (source.width_px(), source.height_px());
        let (max_width_px, max_height_px) = (ask.max_width_px(), ask.max_height_px());
        // Whether the width meets its bound first as the picture shrinks.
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
        // Read off the side that set the scale: the other one is rounded.
        let sample = if wide {
            width_px.div_ceil(target.width_px)
        } else {
            height_px.div_ceil(target.height_px)
        };
        Plan {
            source,
            ask,
            target,
            // At most the source's side, which is within `MAX_SOURCE_SIDE_PX`.
            sample: sample as i32,
        }
    }

    /// The size to decode at.
    pub(crate) fn target(&self) -> Sides {
        self.target
    }

    /// Whether the target is smaller than the source, so that the platform has to be told it.
    pub(crate) fn scales(&self) -> bool {
        self.target.width_px != self.source.width_px()
            || self.target.height_px != self.source.height_px()
    }

    /// The sampling rate to ask the platform's own size for: how many source px one px of the
    /// target covers, rounded up, so that the sampled picture is no larger than the target.
    pub(crate) fn sample(&self) -> i32 {
        self.sample
    }

    /// The platform's sampled `(width, height)`, when it is a size this picture may be decoded
    /// at. The platform works it out from the file, so it is checked as the header is: each
    /// side from 1 to the source's and the ask's, and the pixels within the byte cap.
    pub(crate) fn allowed(&self, (width, height): (i32, i32)) -> Option<Sides> {
        let width_px = u32::try_from(width).ok().filter(|&px| px > 0)?;
        let height_px = u32::try_from(height).ok().filter(|&px| px > 0)?;
        let fits = width_px <= self.source.width_px().min(self.ask.max_width_px())
            && height_px <= self.source.height_px().min(self.ask.max_height_px())
            && u64::from(width_px) * u64::from(height_px) <= MAX_DECODED_PIXELS;
        fits.then_some(Sides {
            width_px,
            height_px,
        })
    }

    /// Whether `sampled` can stand in for the target: no side is short of it by a whole
    /// [`IMAGE_SIZE_STEP_PX`], the rounding already in the ask, nor by more than one part in
    /// [`SHORTFALL_DIVISOR`].
    pub(crate) fn is_close(&self, sampled: Sides) -> bool {
        let close = |side: u32, target: u32| {
            let short = target.saturating_sub(side);
            short < IMAGE_SIZE_STEP_PX && short <= target / SHORTFALL_DIVISOR
        };
        close(sampled.width_px, self.target.width_px)
            && close(sampled.height_px, self.target.height_px)
    }
}

/// The rows of a decode's buffer: 4 bytes a pixel, no padding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rows {
    stride: usize,
    len: usize,
}

impl Rows {
    /// The rows of a picture of `sides` whose smallest stride the platform says is
    /// `minimum_stride` bytes.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooManyPixels`] when rows of that stride pass
    /// [`MAX_DECODED_IMAGE_BYTES`]; [`ImageError::Platform`] when it is not 4 bytes a pixel of
    /// the width. The header documents exactly that (`imagedecoder.h:576-578`), so another
    /// stride means the decoder does not hold the size or the format it was given.
    pub(crate) fn new(sides: Sides, minimum_stride: usize) -> Result<Rows, ImageError> {
        let len = minimum_stride
            .checked_mul(sides.height_px as usize)
            .filter(|&len| len <= MAX_DECODED_IMAGE_BYTES)
            .ok_or(ImageError::TooManyPixels)?;
        if minimum_stride != sides.width_px as usize * PIXEL_BYTES {
            return Err(ImageError::Platform);
        }
        Ok(Rows {
            stride: minimum_stride,
            len,
        })
    }

    /// The bytes from one row to the next.
    pub(crate) fn stride(self) -> usize {
        self.stride
    }

    /// The bytes of every row.
    pub(crate) fn len(self) -> usize {
        self.len
    }
}
