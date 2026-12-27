//! PNG, through `png`: every colour type and depth, interlaced or not. An animated file shows the
//! picture that a reader without animation shows.
//!
//! The package sees only the chunks that make the picture. Text, times, animation frames and every
//! other extra are stepped over before it reads them, so none of its parsers or inflaters for them
//! meets a stranger's bytes. An EXIF block is read here, from the file itself.
//!
//! A picture goes row by row. An interlaced one comes in seven passes over the whole of it, so it
//! is held whole, 8 bits a sample. The package inflates no more than the picture's own size: what a
//! file holds past it is not read.
//!
//! **What it holds** (read in the source of 0.18.1, [`PngFile::package_bytes`]): a buffer of some
//! rows that grows by doubling, one row on its way out, and the inflater's fixed state.

use std::io::{self, BufRead, Read, Seek, SeekFrom};

use ::png::{ColorType, DecodingError, InterlaceInfo, Transformations};
use framebind_core::image::{ImageError, Zeroizing};

use crate::budget::{Budget, FIXED_WORK_BYTES, zeroed};
use crate::canvas::{Canvas, Samples, canvas_bytes};
use crate::color::{ColorConversion, MAX_PROFILE_BYTES, StoredColor};
use crate::orientation::Orientation;
use crate::pieces::{MAX_READ_BYTES, stopped};

const SIGNATURE_BYTES: usize = 8;
/// A chunk's length and type before its data, and its checksum after it.
const CHUNK_HEAD_BYTES: usize = 8;
const CHUNK_TAIL_BYTES: usize = 4;

/// What the package may take for a chunk it reads whole, an unpacked colour profile and a row on
/// its way out, all together: 256 KiB. The widest row takes half of it. A file whose profile leaves
/// too little for its row is read again without the profile.
const MAX_PNG_CHUNK_BYTES: usize = 256 * 1024;

/// A PNG whose header was read.
pub(crate) struct PngFile<'a> {
    encoded: &'a [u8],
    sides: (u32, u32),
    /// The bytes of one pixel as the file stores it, at least 1, and as the package gives it.
    stored_pixel_bytes: u64,
    given_pixel_bytes: u64,
    interlaced: bool,
    orientation: Orientation,
}

/// The next chunk of `rest`: the whole of it, its type and data, and what follows it.
struct Chunk<'a> {
    whole: &'a [u8],
    kind: &'a [u8; 4],
    data: &'a [u8],
    rest: &'a [u8],
}

impl<'a> Chunk<'a> {
    /// `None` at the end, and for a chunk that passes it.
    fn first(rest: &'a [u8]) -> Option<Chunk<'a>> {
        let length = u32::from_be_bytes(*rest.first_chunk()?);
        let length = usize::try_from(length).ok()?;
        let whole = rest.get(..length.checked_add(CHUNK_HEAD_BYTES + CHUNK_TAIL_BYTES)?)?;
        Some(Chunk {
            whole,
            kind: whole[4..].first_chunk()?,
            data: &whole[CHUNK_HEAD_BYTES..CHUNK_HEAD_BYTES + length],
            rest: &rest[whole.len()..],
        })
    }

    /// Whether the package gets it: what makes the picture, and `with_profile` a colour profile
    /// that is not too long to be read. A chunk that is not known and says it is needed goes to
    /// the package too, which refuses the file.
    fn makes_the_picture(&self, with_profile: bool) -> bool {
        // Bit 5 of the type's first byte, the difference between a capital and a small letter.
        let is_critical = self.kind[0] & 0x20 == 0;
        is_critical
            || self.kind == b"tRNS"
            || (with_profile && self.kind == b"iCCP" && self.data.len() <= MAX_PROFILE_BYTES)
    }
}

impl<'a> PngFile<'a> {
    /// Reads the header chunk and looks for an EXIF block.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] when the file does not start with a header chunk.
    pub(crate) fn open(encoded: &'a [u8]) -> Result<PngFile<'a>, ImageError> {
        let chunks = encoded
            .get(SIGNATURE_BYTES..)
            .ok_or(ImageError::Malformed)?;
        let header = Chunk::first(chunks).ok_or(ImageError::Malformed)?;
        let (b"IHDR", Some(&fields)) = (header.kind, header.data.first_chunk::<13>()) else {
            return Err(ImageError::Malformed);
        };
        let [
            w0,
            w1,
            w2,
            w3,
            h0,
            h1,
            h2,
            h3,
            depth,
            color,
            _,
            _,
            interlace,
        ] = fields;
        // The channels the file stores, and the most the package gives for them: a palette becomes
        // colours, and a transparent colour becomes an alpha channel.
        let (stored_channels, given_channels) = match color {
            0 => (1, 2),
            2 => (3, 4),
            3 => (1, 4),
            4 => (2, 2),
            6 => (4, 4),
            _ => return Err(ImageError::Malformed),
        };
        let mut orientation = Orientation::UPRIGHT;
        let mut rest = header.rest;
        while let Some(chunk) = Chunk::first(rest) {
            match chunk.kind {
                b"eXIf" => orientation = Orientation::from_exif(chunk.data),
                b"IEND" => {}
                _ => {
                    rest = chunk.rest;
                    continue;
                }
            }
            break;
        }
        Ok(PngFile {
            encoded,
            sides: (
                u32::from_be_bytes([w0, w1, w2, w3]),
                u32::from_be_bytes([h0, h1, h2, h3]),
            ),
            stored_pixel_bytes: stored_channels * u64::from(depth.div_ceil(8)),
            given_pixel_bytes: given_channels,
            interlaced: interlace != 0,
            orientation,
        })
    }

    pub(crate) fn stored_sides(&self) -> (u32, u32) {
        self.sides
    }

    pub(crate) fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// The picture scaled to `scaled`, the stored sides of the target.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] for a file the package refuses, and the budget's.
    pub(crate) fn decode(
        self,
        scaled: (u32, u32),
        budget: &Budget,
    ) -> Result<(Zeroizing<Vec<u8>>, bool), ImageError> {
        budget.reserve(
            FIXED_WORK_BYTES
                + self.package_bytes()
                + self.whole_bytes()
                + canvas_bytes(self.sides, scaled),
        )?;
        let mut decoded = self.decode_rows(scaled, budget, true);
        // Met before the first row, whose memory is the last that counts.
        if let Err(Refusal::Package(DecodingError::LimitsExceeded)) = decoded {
            decoded = self.decode_rows(scaled, budget, false);
        }
        decoded.map_err(|error| match error {
            Refusal::Ours(error) => error,
            Refusal::Package(error) => match (budget.check(), error) {
                (Err(stopped), _) => stopped,
                (Ok(()), DecodingError::LimitsExceeded) => ImageError::TooManyPixels,
                (Ok(()), _) => ImageError::Malformed,
            },
        })
    }

    fn decode_rows(
        &self,
        scaled: (u32, u32),
        budget: &Budget,
        with_profile: bool,
    ) -> Result<(Zeroizing<Vec<u8>>, bool), Refusal> {
        let limits = ::png::Limits {
            bytes: MAX_PNG_CHUNK_BYTES,
        };
        let chunks = PictureChunks::new(self.encoded, with_profile, budget);
        let mut decoder = ::png::Decoder::new_with_limits(chunks, limits);
        // Palettes become colours, fewer than 8 bits and 16 bits become 8, and a transparent colour
        // becomes an alpha channel.
        decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
        let mut reader = decoder.read_info()?;
        let (layout, stored) = match reader.output_color_type().0 {
            ColorType::Grayscale => (Samples::Grey, StoredColor::Grey),
            ColorType::GrayscaleAlpha => (Samples::GreyAlpha, StoredColor::Grey),
            ColorType::Rgb => (Samples::Rgb, StoredColor::Rgb),
            ColorType::Rgba => (Samples::Rgba, StoredColor::Rgb),
            ColorType::Indexed => return Err(Refusal::Ours(ImageError::Malformed)),
        };
        let profile = reader.info().icc_profile.as_deref();
        let colors = profile.and_then(|profile| ColorConversion::from_profile(profile, stored));
        let mut canvas = Canvas::new(self.sides, scaled, self.orientation, colors, budget)?;
        if self.interlaced {
            let row_bytes = reader
                .output_line_size(self.sides.0)
                .ok_or(ImageError::TooManyPixels)?;
            // Within the reserve above, which counts the most a pixel takes.
            let mut whole = zeroed(row_bytes * self.sides.1 as usize)?;
            let bits = 8 * layout_bytes(layout);
            while let Some(row) = reader.next_interlaced_row()? {
                let InterlaceInfo::Adam7(pass) = row.interlace() else {
                    return Err(Refusal::Ours(ImageError::Malformed));
                };
                ::png::expand_interlaced_row(&mut whole, row_bytes, row.data(), pass, bits);
            }
            reader.finish()?;
            for row in whole.chunks_exact(row_bytes) {
                canvas.row(row, layout)?;
            }
        } else {
            while let Some(row) = reader.next_row()? {
                canvas.row(row.data(), layout)?;
            }
            // Reads the rest up to the end chunk, so damage after the last row is found too.
            reader.finish()?;
        }
        Ok(canvas.finish()?)
    }

    /// An upper bound of what the package holds.
    ///
    /// Its buffer starts at 128 KiB at most. It moves its rows back to the start once they are 4
    /// rows or 128 KiB into it, holds up to 2 rows and 40 KiB beyond that place, and grows by 8
    /// KiB. A vector that grows doubles, and holds the old block beside the new one while it
    /// copies.
    fn package_bytes(&self) -> u64 {
        let row = u64::from(self.sides.0) * self.stored_pixel_bytes + 1;
        let longest = (4 * row + 64).max(128 * 1024) + 2 * row + 48 * 1024;
        let given_row = u64::from(self.sides.0) * self.given_pixel_bytes;
        3 * (longest + MAX_PNG_CHUNK_BYTES as u64) + given_row
    }

    /// An interlaced picture, held whole.
    fn whole_bytes(&self) -> u64 {
        if self.interlaced {
            u64::from(self.sides.0) * u64::from(self.sides.1) * self.given_pixel_bytes
        } else {
            0
        }
    }
}

/// The bytes of one pixel of `layout`.
fn layout_bytes(layout: Samples) -> u8 {
    match layout {
        Samples::Grey => 1,
        Samples::GreyAlpha => 2,
        Samples::Rgb => 3,
        Samples::Rgba | Samples::RgbUnused => 4,
    }
}

/// Why a decode ended: an error of ours, or the package's, which is read once and dropped.
enum Refusal {
    Ours(ImageError),
    Package(DecodingError),
}

impl From<ImageError> for Refusal {
    fn from(error: ImageError) -> Refusal {
        Refusal::Ours(error)
    }
}

impl From<DecodingError> for Refusal {
    fn from(error: DecodingError) -> Refusal {
        Refusal::Package(error)
    }
}

/// The file with every chunk left out that does not make the picture. Each read asks the budget.
struct PictureChunks<'a> {
    /// What is left of the signature or the chunk being read.
    current: &'a [u8],
    rest: &'a [u8],
    with_profile: bool,
    budget: &'a Budget<'a>,
}

impl<'a> PictureChunks<'a> {
    fn new(encoded: &'a [u8], with_profile: bool, budget: &'a Budget<'a>) -> PictureChunks<'a> {
        let (current, rest) = encoded.split_at(SIGNATURE_BYTES.min(encoded.len()));
        PictureChunks {
            current,
            rest,
            with_profile,
            budget,
        }
    }
}

impl BufRead for PictureChunks<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.budget.check().map_err(|_| stopped())?;
        while self.current.is_empty() {
            let Some(chunk) = Chunk::first(self.rest) else {
                break;
            };
            self.rest = chunk.rest;
            if chunk.makes_the_picture(self.with_profile) {
                self.current = chunk.whole;
            }
        }
        Ok(&self.current[..self.current.len().min(MAX_READ_BYTES)])
    }

    fn consume(&mut self, amount: usize) {
        self.current = &self.current[amount..];
    }
}

impl Read for PictureChunks<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let ready = self.fill_buf()?;
        let amount = ready.len().min(out.len());
        out[..amount].copy_from_slice(&ready[..amount]);
        self.consume(amount);
        Ok(amount)
    }
}

/// The package asks for a reader that can seek, and never seeks.
impl Seek for PictureChunks<'_> {
    fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
