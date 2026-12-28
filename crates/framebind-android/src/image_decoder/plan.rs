//! The checks and the arithmetic of a decode, without platform calls.
//!
//! A picture's header is hostile input, and so is every number the platform derives from it. Each
//! is checked here before a buffer is made.

use framebind_core::image::{
    DecodeAsk, IMAGE_SIZE_STEP_PX, ImageError, ImageHeader, MAX_DECODED_IMAGE_BYTES,
};
pub(crate) use framebind_host::picture_size::Sides;
use framebind_host::picture_size::{MAX_DECODED_PIXELS, PIXEL_BYTES, Target};

// `AImageDecoder`'s result codes, declared here for every target. `platform.rs` checks them against
// `ndk-sys`.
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

/// `ANDROID_BITMAP_FLAGS_ALPHA_OPAQUE`.
pub(super) const ALPHA_OPAQUE: i32 = 1;

/// A sampled size may fall short of the target by one part in this many. A smaller picture is drawn
/// scaled up and looks soft.
const SHORTFALL_DIVISOR: u32 = 8;

/// Why creating a decoder or decoding failed. The codes not named here have no cause of ours in a
/// decode from a buffer, so the file is blamed.
pub(super) fn failure(code: i32) -> ImageError {
    match code {
        UNSUPPORTED_FORMAT => ImageError::Unsupported,
        INTERNAL_ERROR => ImageError::Platform,
        _ => ImageError::Malformed,
    }
}

/// The result of creating a decoder or decoding.
///
/// # Errors
///
/// Every code but success. A partial decode (`INCOMPLETE`, `ERROR`) leaves lines transparent, so it
/// is refused too.
pub(crate) fn check_result(code: i32) -> Result<(), ImageError> {
    if code == SUCCESS {
        Ok(())
    } else {
        Err(failure(code))
    }
}

/// The result of setting or reading an option.
///
/// # Errors
///
/// [`ImageError::Platform`] for every code but success. The options are the same for every picture,
/// so the file is not to blame.
pub(super) fn check_option(code: i32) -> Result<(), ImageError> {
    if code == SUCCESS {
        Ok(())
    } else {
        Err(ImageError::Platform)
    }
}

/// The picture's upright `(width, height)`, checked against the caps of a source.
///
/// # Errors
///
/// [`ImageError::Malformed`] for a side of 0 or less, and [`ImageHeader::new`]'s errors for the
/// caps.
pub(crate) fn read_header((width, height): (i32, i32)) -> Result<ImageHeader, ImageError> {
    let side = |px: i32| u32::try_from(px).map_err(|_| ImageError::Malformed);
    ImageHeader::new(side(width)?, side(height)?)
}

/// The size a picture is decoded at: the largest with the source's aspect that fits the ask, the
/// source and [`MAX_DECODED_IMAGE_BYTES`].
pub(crate) struct Plan {
    source: ImageHeader,
    ask: DecodeAsk,
    target: Sides,
    sample: i32,
}

impl Plan {
    pub(crate) fn new(source: ImageHeader, ask: DecodeAsk) -> Plan {
        let (width_px, height_px) = (source.width_px(), source.height_px());
        let Target {
            sides: target,
            wide,
        } = Target::new(source, ask);
        // From the side that set the scale, as the other one is rounded.
        let sample = if wide {
            width_px.div_ceil(target.width_px())
        } else {
            height_px.div_ceil(target.height_px())
        };
        Plan {
            source,
            ask,
            target,
            // At most the source's side, which is within `MAX_SOURCE_SIDE_PX`.
            sample: sample as i32,
        }
    }

    pub(crate) fn target(&self) -> Sides {
        self.target
    }

    /// Whether the target is smaller than the source.
    pub(crate) fn scales(&self) -> bool {
        self.target.width_px() != self.source.width_px()
            || self.target.height_px() != self.source.height_px()
    }

    /// How many source px one target px covers, rounded up, so that the sampled picture is no
    /// larger than the target.
    pub(crate) fn sample(&self) -> i32 {
        self.sample
    }

    /// The platform's sampled size, if this picture may be decoded at it. The platform works it out
    /// from the file, so it is checked like the header.
    pub(crate) fn allowed(&self, (width, height): (i32, i32)) -> Option<Sides> {
        let width_px = u32::try_from(width).ok().filter(|&px| px > 0)?;
        let height_px = u32::try_from(height).ok().filter(|&px| px > 0)?;
        let fits = width_px <= self.source.width_px().min(self.ask.max_width_px())
            && height_px <= self.source.height_px().min(self.ask.max_height_px())
            && u64::from(width_px) * u64::from(height_px) <= MAX_DECODED_PIXELS;
        fits.then_some(Sides::new(width_px, height_px))
    }

    /// Whether `sampled` can stand in for the target: each side is short by less than
    /// [`IMAGE_SIZE_STEP_PX`], the rounding already in the ask, and by at most one part in
    /// [`SHORTFALL_DIVISOR`].
    pub(crate) fn is_close(&self, sampled: Sides) -> bool {
        let close = |side: u32, target: u32| {
            let short = target.saturating_sub(side);
            short < IMAGE_SIZE_STEP_PX && short <= target / SHORTFALL_DIVISOR
        };
        close(sampled.width_px(), self.target.width_px())
            && close(sampled.height_px(), self.target.height_px())
    }
}

/// The rows of a decode's buffer, 4 bytes a pixel with no padding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rows {
    stride: usize,
    len: usize,
}

impl Rows {
    /// # Errors
    ///
    /// [`ImageError::TooManyPixels`] when the rows pass [`MAX_DECODED_IMAGE_BYTES`].
    /// [`ImageError::Platform`] when `minimum_stride` is not 4 bytes a pixel, as `imagedecoder.h`
    /// documents it: the decoder then does not have the size or the format it was given.
    pub(crate) fn new(sides: Sides, minimum_stride: usize) -> Result<Rows, ImageError> {
        let len = minimum_stride
            .checked_mul(sides.height_px() as usize)
            .filter(|&len| len <= MAX_DECODED_IMAGE_BYTES)
            .ok_or(ImageError::TooManyPixels)?;
        if minimum_stride != sides.width_px() as usize * PIXEL_BYTES {
            return Err(ImageError::Platform);
        }
        Ok(Rows {
            stride: minimum_stride,
            len,
        })
    }

    pub(crate) fn stride(self) -> usize {
        self.stride
    }

    pub(crate) fn len(self) -> usize {
        self.len
    }
}
