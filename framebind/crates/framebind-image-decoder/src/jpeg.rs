//! JPEG, through `zune-jpeg`: baseline, extended sequential and progressive files with Huffman
//! codes and 8 bits a sample. Every other kind (lossless, arithmetic codes, 12 bits) is
//! unsupported.
//!
//! The package decodes at an eighth of the size to the whole of it, in steps of an eighth, and the
//! smallest step that is no smaller than the target is taken; the canvas scales the rest. It runs
//! in its strict mode, which refuses a file whose data ends early, and polls the budget itself,
//! about every 1,024 blocks and at each marker.
//!
//! **What it holds** (read in the source of 0.5.19, [`JpegFile::package_bytes`]): a file whose
//! first scan has every component goes row by row. A progressive one keeps every coefficient of the
//! picture in 2 bytes, with a mask of 8 bytes for each 64. A sequential one whose components come
//! in scans of their own keeps every coefficient in 4 bytes. A reduced decode also keeps each
//! component's reduced plane, 2 bytes a sample. The notes in the file (profile, EXIF, XMP) are held
//! to 64 KiB each.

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

/// The most scans of one file. Each scan walks the whole picture again, so a small file with
/// thousands of them would decode for hours. A file with more is refused as malformed.
pub(crate) const MAX_JPEG_SCANS: usize = 100;

/// The bytes of one pixel the package writes. It has no way from a file that stores red, green and
/// blue to RGBA, so it writes RGB for every file.
const PIXEL_BYTES: usize = 3;

/// A block's side, in samples.
const BLOCK_PX: u64 = 8;

/// How the package keeps the coefficients of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coefficients {
    /// One row of blocks at a time.
    ByRow,
    /// All of them until the last scan: 16 bits each, and 64 bits for each block.
    Progressive,
    /// All of them until the last scan, 32 bits each.
    InScansOfTheirOwn,
}

/// One component's sampling factors, across and down.
type Sampling = (u64, u64);

/// A JPEG whose header was read.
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
    /// [`ImageError::Unsupported`] for a kind of JPEG the decoder does not read,
    /// [`ImageError::Malformed`] for a header that cannot be read, and the budget's.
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

    /// The picture scaled to `scaled`, the stored sides of the target.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] for a scan that cannot be read or ends early, and the budget's.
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
        // Within the budget, so it fits.
        let mut pixels = zeroed(pixel_bytes as usize)?;
        let decoded = match reduced_scale(eighths) {
            Some(scale) => self.decoder.decode_scaled_into(scale, &mut pixels),
            None => self.decoder.decode_into(&mut pixels),
        };
        decoded.map_err(|error| refusal(&error, budget))?;
        // The package's buffers go before the canvas makes its own.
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

    /// An upper bound of what the package holds for a decode at `eighths` of the size, the picture
    /// it writes to left out.
    fn package_bytes(&self, eighths: u32) -> u64 {
        let across_max = self.sampling.iter().map(|&(across, _)| across).max();
        let down_max = self.sampling.iter().map(|&(_, down)| down).max();
        let (across_max, down_max) = (across_max.unwrap_or(1), down_max.unwrap_or(1));
        // The picture in the largest units its scans are made of.
        let wide = u64::from(self.sides.0).div_ceil(BLOCK_PX * across_max);
        let high = u64::from(self.sides.1).div_ceil(BLOCK_PX * down_max);
        let widest = wide * across_max * BLOCK_PX;
        // Two scratch rows of blocks for the upsampling, and four rows of reduced samples.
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
            // into, of which one is made anew when its size changes.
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
        // The caller checks the sides, with the error a side past the cap has.
        .set_max_width(u16::MAX.into())
        .set_max_height(u16::MAX.into())
        .set_strict_mode(true)
        .set_use_unsafe(false)
        .jpeg_set_max_scans(MAX_JPEG_SCANS)
        .jpeg_set_max_metadata_size(MAX_PROFILE_BYTES)
        .jpeg_set_out_colorspace(ColorSpace::RGB)
}

/// The package's error as the port's. Its message is dropped here.
fn refusal(error: &DecodeErrors, budget: &Budget) -> ImageError {
    if let Err(stopped) = budget.check() {
        return stopped;
    }
    match error {
        DecodeErrors::Unsupported(_) => ImageError::Unsupported,
        // The package has no error of its own for memory it was refused.
        DecodeErrors::FormatStatic(message) if message.starts_with("Could not allocate") => {
            ImageError::Platform
        }
        _ => ImageError::Malformed,
    }
}

/// The sides at `eighths` of the size, as the package rounds them: up.
fn reduced_sides((width, height): (u32, u32), eighths: u32) -> (u32, u32) {
    let reduced = |side: u32| (side * eighths).div_ceil(8);
    (reduced(width), reduced(height))
}

/// The fewest eighths of the size that are no smaller than `scaled` on either side.
fn smallest_step(sides: (u32, u32), scaled: (u32, u32)) -> u32 {
    (1..8)
        .find(|&eighths| {
            let reduced = reduced_sides(sides, eighths);
            reduced.0 >= scaled.0 && reduced.1 >= scaled.1
        })
        .unwrap_or(8)
}

/// The package's name for a step; `None` for the whole size, which it decodes on another path.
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
