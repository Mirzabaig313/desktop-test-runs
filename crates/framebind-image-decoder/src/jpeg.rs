//! JPEG, through `zune-jpeg`: baseline, extended sequential and progressive files with Huffman
//! codes and 8 bits a sample.
//!
//! The package can decode at any number of eighths of the size. The smallest step that covers the
//! target is used, and the canvas scales the rest.

use ::zune_jpeg::errors::DecodeErrors;
use ::zune_jpeg::zune_core::bytestream::ZCursor;
use ::zune_jpeg::zune_core::colorspace::ColorSpace;
use ::zune_jpeg::zune_core::options::DecoderOptions;
use ::zune_jpeg::{JpegDecoder, JpegScale};
use framebind_core::image::{ImageError, Zeroizing};

use crate::budget::{Budget, FIXED_WORK_BYTES, zeroed};
use crate::canvas::{Canvas, Samples, canvas_bytes};
use crate::color::{ColorConversion, MAX_PROFILE_BYTES, StoredColor};
use crate::orientation::Orientation;

/// Each scan walks the whole picture again, so a small file with thousands of them would decode for
/// hours. A file with more is refused as malformed.
pub(crate) const MAX_JPEG_SCANS: usize = 100;

/// RGB: the package cannot write RGBA for files that store red, green and blue.
const PIXEL_BYTES: usize = 3;

/// In samples.
const BLOCK_PX: u64 = 8;

/// How much the package buffers, read in the source of `zune-jpeg` 0.5.19.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coefficients {
    /// One row of blocks at a time.
    ByRow,
    /// The whole picture, 16 bits a coefficient and 64 bits a block.
    Progressive,
    /// The whole picture, 32 bits a coefficient.
    InScansOfTheirOwn,
}

/// Horizontal and vertical sampling factor.
type Sampling = (u64, u64);

pub(crate) struct JpegFile<'a> {
    decoder: JpegDecoder<ZCursor<&'a [u8]>>,
    sides: (u32, u32),
    sampling: Vec<Sampling>,
    coefficients: Coefficients,
}

impl<'a> JpegFile<'a> {
    /// Reads the header, up to the first scan.
    ///
    /// # Errors
    ///
    /// [`ImageError::Unsupported`] for a kind of JPEG that is not read, [`ImageError::Malformed`]
    /// for a broken header, and those of [`Budget::check`].
    pub(crate) fn open(encoded: &'a [u8], budget: &Budget) -> Result<JpegFile<'a>, ImageError> {
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(encoded), options());
        let stop = budget.stop().clone();
        decoder.set_cancel(move || stop.check().is_err());
        decoder
            .decode_headers()
            .map_err(|error| refusal(&error, budget))?;
        let info = decoder.info().ok_or(ImageError::Malformed)?;
        if info.sof.is_lossless() || info.pixel_density != 8 {
            return Err(ImageError::Unsupported);
        }
        let progressive = info.sof.is_progressive();
        let buffers_all = decoder
            .buffers_all_coefficients()
            .ok_or(ImageError::Malformed)?;
        let layout = decoder.raw_output().layout().ok_or(ImageError::Malformed)?;
        let sampling: Vec<Sampling> = layout
            .iter()
            .take(info.components.into())
            .map(|plane| {
                (
                    plane.horizontal_sampling_factor as u64,
                    plane.vertical_sampling_factor as u64,
                )
            })
            .collect();
        if sampling
            .iter()
            .any(|&(across, down)| across == 0 || down == 0)
        {
            return Err(ImageError::Malformed);
        }
        Ok(JpegFile {
            decoder,
            sides: (info.width.into(), info.height.into()),
            sampling,
            coefficients: match (buffers_all, progressive) {
                (false, _) => Coefficients::ByRow,
                (true, true) => Coefficients::Progressive,
                (true, false) => Coefficients::InScansOfTheirOwn,
            },
        })
    }

    pub(crate) fn stored_sides(&self) -> (u32, u32) {
        self.sides
    }

    pub(crate) fn orientation(&self) -> Orientation {
        self.decoder
            .exif()
            .map_or(Orientation::UPRIGHT, |block| Orientation::from_exif(block))
    }

    /// Decodes the picture scaled to `scaled`, the target before the turn.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] for a scan that is broken or ends early, and those of
    /// [`Budget::reserve`].
    pub(crate) fn decode(
        mut self,
        scaled: (u32, u32),
        budget: &Budget,
    ) -> Result<(Zeroizing<Vec<u8>>, bool), ImageError> {
        let eighths = smallest_step(self.sides, scaled);
        let reduced = reduced_sides(self.sides, eighths);
        let pixel_bytes = u64::from(reduced.0) * u64::from(reduced.1) * PIXEL_BYTES as u64;
        let work = self
            .package_bytes(eighths)
            .max(canvas_bytes(reduced, scaled));
        budget.reserve(FIXED_WORK_BYTES + pixel_bytes + work)?;
        let orientation = self.orientation();
        let colors = self.color_conversion();
        // Fits a `usize`: it is within the budget.
        let mut pixels = zeroed(pixel_bytes as usize)?;
        let decoded = match reduced_scale(eighths) {
            Some(scale) => self.decoder.decode_scaled_into(scale, &mut pixels),
            None => self.decoder.decode_into(&mut pixels),
        };
        decoded.map_err(|error| refusal(&error, budget))?;
        // Frees the package's buffers before the canvas makes its own.
        drop(self);
        let mut canvas = Canvas::new(reduced, scaled, orientation, colors, budget)?;
        for row in pixels.chunks_exact(reduced.0 as usize * PIXEL_BYTES) {
            canvas.row(row, Samples::Rgb)?;
        }
        canvas.finish()
    }

    fn color_conversion(&self) -> Option<ColorConversion> {
        let stored = if self.sampling.len() == 1 {
            StoredColor::Grey
        } else {
            StoredColor::Rgb
        };
        ColorConversion::from_profile(&self.decoder.icc_profile()?, stored)
    }

    /// An upper bound of what the package holds at `eighths` of the size, beside the output.
    fn package_bytes(&self, eighths: u32) -> u64 {
        let across_max = self.sampling.iter().map(|&(across, _)| across).max();
        let down_max = self.sampling.iter().map(|&(_, down)| down).max();
        let (across_max, down_max) = (across_max.unwrap_or(1), down_max.unwrap_or(1));
        // The sides in the largest units a scan is made of.
        let wide = u64::from(self.sides.0).div_ceil(BLOCK_PX * across_max);
        let high = u64::from(self.sides.1).div_ceil(BLOCK_PX * down_max);
        let widest = wide * across_max * BLOCK_PX;
        // Two scratch rows of blocks for upsampling, and four rows of reduced samples.
        let mut bytes = widest * BLOCK_PX * 2 * 2 + widest * 4 * 2;
        for &(across, down) in &self.sampling {
            let stride = wide * across * BLOCK_PX;
            let samples = stride * high * down * BLOCK_PX;
            bytes += match self.coefficients {
                Coefficients::ByRow => 0,
                Coefficients::Progressive => samples * 2 + samples / 8,
                Coefficients::InScansOfTheirOwn => samples * 4,
            };
            // A row of blocks, the two rows kept for the next one, and the rows they are upsampled
            // into, one of which is reallocated when its size changes.
            let copies = (across_max / across) * (down_max / down);
            bytes += stride * (down * BLOCK_PX * 2 + down * 4 + down * copies * 2);
            bytes += stride * copies.max(down) * BLOCK_PX * 2 * 2 * 2;
            if eighths < 8 {
                let reduced = (wide * across_max * u64::from(eighths))
                    * (high * down_max * u64::from(eighths));
                bytes += reduced * 2;
            }
        }
        bytes
    }
}

fn options() -> DecoderOptions {
    DecoderOptions::default()
        // The caller checks the sides, for the right error.
        .set_max_width(u16::MAX.into())
        .set_max_height(u16::MAX.into())
        .set_strict_mode(true)
        .set_use_unsafe(false)
        .jpeg_set_max_scans(MAX_JPEG_SCANS)
        .jpeg_set_max_metadata_size(MAX_PROFILE_BYTES)
        .jpeg_set_out_colorspace(ColorSpace::RGB)
}

/// The package's error without its message.
fn refusal(error: &DecodeErrors, budget: &Budget) -> ImageError {
    if let Err(stopped) = budget.check() {
        return stopped;
    }
    match error {
        DecodeErrors::Unsupported(_) => ImageError::Unsupported,
        // The package has no separate error for a failed allocation.
        DecodeErrors::FormatStatic(message) if message.starts_with("Could not allocate") => {
            ImageError::Platform
        }
        _ => ImageError::Malformed,
    }
}

/// The package rounds up.
fn reduced_sides((width, height): (u32, u32), eighths: u32) -> (u32, u32) {
    let reduced = |side: u32| (side * eighths).div_ceil(8);
    (reduced(width), reduced(height))
}

/// The fewest eighths that cover `scaled` on both sides.
fn smallest_step(sides: (u32, u32), scaled: (u32, u32)) -> u32 {
    (1..8)
        .find(|&eighths| {
            let reduced = reduced_sides(sides, eighths);
            reduced.0 >= scaled.0 && reduced.1 >= scaled.1
        })
        .unwrap_or(8)
}

/// `None` for the full size, which has its own call in the package.
fn reduced_scale(eighths: u32) -> Option<JpegScale> {
    Some(match eighths {
        1 => JpegScale::Eighth,
        2 => JpegScale::Quarter,
        3 => JpegScale::ThreeEighths,
        4 => JpegScale::Half,
        5 => JpegScale::FiveEighths,
        6 => JpegScale::ThreeQuarters,
        7 => JpegScale::SevenEighths,
        _ => return None,
    })
}
