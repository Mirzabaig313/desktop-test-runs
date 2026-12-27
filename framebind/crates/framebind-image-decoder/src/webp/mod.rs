//! WebP, through `image-webp`: lossy and lossless, with or without alpha, and the first frame of an
//! animation.
//!
//! The container is read here. The package gets a small file made on the spot, which holds the one
//! picture and its alpha and nothing else, so its readers of animations, profiles and notes meet no
//! stranger's bytes, and the sides inside the picture's own data are compared with the container's
//! before the package makes a buffer from them.
//!
//! **Where a decode ends.** The package reads through [`Pieces`], which asks the budget. A lossless
//! picture is read to its last pixel, and only the inverse transforms run after that. A lossy
//! picture is read into memory first, and its whole decode runs to its end, so [`lossy_ms`] works
//! out how long that can take, and one past [`MAX_LOSSY_MS`] is refused.
//!
//! **What the package holds** (read in the source of 0.2.5): [`WebPFile::package_bytes`]. The
//! memory of a lossless picture's code tables follows from no side of the picture, so [`tables`]
//! works it out from the data before the package reads it.

pub(crate) mod tables;

use ::image_webp::WebPDecoder;
use framebind_core::image::{ImageError, ImageHeader, Zeroizing};

use crate::budget::{Budget, FIXED_WORK_BYTES, zeroed};
use crate::canvas::{Canvas, Samples, canvas_bytes};
use crate::color::{ColorConversion, StoredColor};
use crate::orientation::Orientation;
use crate::pieces::Pieces;

/// The chunk type and size before a chunk's data.
const CHUNK_HEAD_BYTES: usize = 8;
/// `RIFF`, its size and `WEBP`.
const FILE_HEAD_BYTES: usize = 12;
/// The place, the sides, the duration and the flags before a frame's own chunks.
const FRAME_HEAD_BYTES: usize = 16;

/// The bits of the extended header's flags.
const FLAG_ANIMATION: u8 = 0x02;
const FLAG_ALPHA: u8 = 0x10;

/// The largest number a lossy picture's 24-bit partition size can hold. The package makes a buffer
/// of that size before it looks whether the data is there.
const MAX_CLAIMED_PARTITION_BYTES: u64 = 1 << 24;

/// The longest a lossy picture may take by [`lossy_ms`], in ms: nothing can stop its decode, which
/// runs past a cancel and past the time of a decode.
const MAX_LOSSY_MS: u64 = 1_000;

/// The longest that a lossy picture of these sides was seen to take the package, in ms: measured on
/// a Linux machine with an AMD EPYC processor, so a slower computer takes longer.
///
/// The costliest files made (`src/tests/time.rs`) predict each 4 by 4 pixels on its own and filter
/// every edge. With coefficients that take next to no data they take 27 ns a pixel. More data makes
/// more of each coefficient, at most 91 ns a byte, up to 150 ns a pixel.
fn lossy_ms((width, height): (u32, u32), data_bytes: usize) -> u64 {
    let pixels = u64::from(width) * u64::from(height);
    (pixels * 27 + data_bytes as u64 * 91) / 1_000_000
}

/// The data of a picture, as its chunk names it.
#[derive(Clone, Copy)]
enum Bitstream<'a> {
    /// `VP8 `, and the `ALPH` chunk before it.
    Lossy {
        data: &'a [u8],
        alpha: Option<&'a [u8]>,
    },
    /// `VP8L`, and whether it says that its alpha is used.
    Lossless { data: &'a [u8], has_alpha: bool },
}

/// Where the picture lies on the canvas.
#[derive(Clone, Copy)]
struct Place {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

/// A WebP whose container and picture header were read.
pub(crate) struct WebPFile<'a> {
    canvas: (u32, u32),
    place: Place,
    bitstream: Bitstream<'a>,
    profile: Option<&'a [u8]>,
    orientation: Orientation,
}

/// A chunk's type and data.
type Chunk<'a> = (&'a [u8; 4], &'a [u8]);

/// The chunks of a file or a frame, in order.
struct Chunks<'a> {
    rest: &'a [u8],
}

impl<'a> Chunks<'a> {
    /// The next chunk's type and data; `None` once fewer bytes are left than a chunk's head.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] for a chunk that passes the end.
    fn next(&mut self) -> Result<Option<Chunk<'a>>, ImageError> {
        let Some(head) = self.rest.first_chunk::<CHUNK_HEAD_BYTES>() else {
            return Ok(None);
        };
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let after_head = &self.rest[CHUNK_HEAD_BYTES..];
        let data = after_head.get(..size).ok_or(ImageError::Malformed)?;
        let kind = self.rest.first_chunk().ok_or(ImageError::Malformed)?;
        // A chunk of an odd size has a byte of padding, which some writers leave off at the end.
        self.rest = after_head.get(size + size % 2..).unwrap_or_default();
        Ok(Some((kind, data)))
    }
}

impl<'a> WebPFile<'a> {
    /// Reads the container and the picture's own header.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] when either cannot be read or they disagree about the sides, and
    /// [`ImageError::TooManyPixels`] for a frame past the caps of a source.
    pub(crate) fn open(encoded: &'a [u8]) -> Result<WebPFile<'a>, ImageError> {
        let size = encoded
            .get(4..8)
            .and_then(|size| size.first_chunk())
            .map(|&size| u32::from_le_bytes(size) as usize)
            .ok_or(ImageError::Malformed)?;
        let end = size.saturating_add(8).min(encoded.len());
        let chunks = encoded
            .get(FILE_HEAD_BYTES..end)
            .ok_or(ImageError::Malformed)?;
        let mut chunks = Chunks { rest: chunks };
        let (kind, data) = chunks.next()?.ok_or(ImageError::Malformed)?;
        if kind == b"VP8X" {
            return Self::open_extended(data, chunks);
        }
        let bitstream = Bitstream::from_chunk(kind, data, None).ok_or(ImageError::Malformed)?;
        let (width, height) = bitstream.sides()?;
        Ok(WebPFile {
            canvas: (width, height),
            place: Place {
                left: 0,
                top: 0,
                width,
                height,
            },
            bitstream,
            profile: None,
            orientation: Orientation::UPRIGHT,
        })
    }

    /// A file with an extended header: `head`, then `chunks`.
    fn open_extended(head: &'a [u8], mut chunks: Chunks<'a>) -> Result<WebPFile<'a>, ImageError> {
        let &[flags, _, _, _, w0, w1, w2, h0, h1, h2] =
            head.first_chunk().ok_or(ImageError::Malformed)?;
        let canvas = (1 + u24([w0, w1, w2]), 1 + u24([h0, h1, h2]));
        let mut picture = None;
        let mut alpha = None;
        let mut profile = None;
        let mut exif = None;
        while let Some((kind, data)) = chunks.next()? {
            match kind {
                b"ICCP" => profile = profile.or(Some(data)),
                b"EXIF" => exif = exif.or(Some(data)),
                _ if picture.is_some() => {}
                b"ANMF" if flags & FLAG_ANIMATION != 0 => picture = Some(open_frame(data)?),
                b"ALPH" => alpha = alpha.or(Some(data)),
                _ => {
                    let still = (flags & FLAG_ANIMATION == 0)
                        .then(|| Bitstream::from_chunk(kind, data, alpha));
                    picture = still.flatten().map(|bitstream| {
                        let place = Place {
                            left: 0,
                            top: 0,
                            width: canvas.0,
                            height: canvas.1,
                        };
                        (place, bitstream)
                    });
                }
            }
        }
        let (place, bitstream) = picture.ok_or(ImageError::Malformed)?;
        let fits = place.left + place.width <= canvas.0 && place.top + place.height <= canvas.1;
        if bitstream.sides()? != (place.width, place.height) || !fits {
            return Err(ImageError::Malformed);
        }
        Ok(WebPFile {
            canvas,
            place,
            bitstream,
            profile,
            orientation: exif.map_or(Orientation::UPRIGHT, Orientation::from_exif),
        })
    }

    pub(crate) fn stored_sides(&self) -> (u32, u32) {
        self.canvas
    }

    pub(crate) fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// The picture scaled to `scaled`, the stored sides of the target.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] for data the package refuses, [`ImageError::TooManyPixels`] for a
    /// lossy picture that would take it too long, and the budget's.
    pub(crate) fn decode(
        &self,
        scaled: (u32, u32),
        budget: &Budget,
    ) -> Result<(Zeroizing<Vec<u8>>, bool), ImageError> {
        // The canvas may be larger than the frame, whose sides are within their own type's reach.
        let sides = (self.place.width, self.place.height);
        ImageHeader::new(sides.0, sides.1)?;
        if let Bitstream::Lossy { data, .. } = self.bitstream
            && lossy_ms(sides, data.len()) > MAX_LOSSY_MS
        {
            return Err(ImageError::TooManyPixels);
        }
        let layout = self.bitstream.layout();
        let row_bytes = self.place.width as usize * layout_bytes(layout);
        let pixel_bytes = row_bytes as u64 * u64::from(self.place.height);
        let fixed = FIXED_WORK_BYTES + pixel_bytes;
        budget.reserve(fixed + canvas_bytes(self.canvas, scaled))?;
        budget.reserve(fixed + self.package_bytes(fixed, budget)?)?;
        // Within the budget, so it fits.
        let mut pixels = zeroed(pixel_bytes as usize)?;
        self.read_picture(&mut pixels, budget)?;
        budget.check()?;
        let colors = self
            .profile
            .and_then(|profile| ColorConversion::from_profile(profile, StoredColor::Rgb));
        let mut canvas = Canvas::new(self.canvas, scaled, self.orientation, colors, budget)?;
        let above = self.place.top;
        let below = self.canvas.1 - above - self.place.height;
        for _ in 0..above {
            canvas.row(&[], layout)?;
        }
        for row in pixels.chunks_exact(row_bytes) {
            canvas.row_from(self.place.left, row, layout)?;
        }
        for _ in 0..below {
            canvas.row(&[], layout)?;
        }
        canvas.finish()
    }

    /// Has the package decode the picture into `pixels`, from a file that holds only it.
    fn read_picture(&self, pixels: &mut [u8], budget: &Budget) -> Result<(), ImageError> {
        let file = self.alone()?;
        let pieces = file.pieces();
        let refused = |_| budget.check().err().unwrap_or(ImageError::Malformed);
        let mut decoder = WebPDecoder::new(Pieces::new(&pieces, budget)).map_err(refused)?;
        decoder.read_image(pixels).map_err(refused)
    }

    /// The file made for the package.
    fn alone(&self) -> Result<PictureAlone<'a>, ImageError> {
        let sides = (self.place.width, self.place.height);
        Ok(match self.bitstream {
            Bitstream::Lossy { data, alpha: None } => PictureAlone {
                head: file_head(None, b"VP8 ", data, 0)?,
                first: data,
                between: Vec::new(),
                second: &[],
            },
            Bitstream::Lossy {
                data,
                alpha: Some(alpha),
            } => {
                let between = chunk_head(b"VP8 ", data)?;
                let after = between.len() + data.len() + data.len() % 2;
                PictureAlone {
                    head: file_head(Some(sides), b"ALPH", alpha, after)?,
                    first: alpha,
                    between,
                    second: data,
                }
            }
            // Under an extended header that names alpha the package writes the four channels it
            // decodes. Without one it decodes them into a buffer of its own and copies three.
            Bitstream::Lossless { data, .. } => PictureAlone {
                head: file_head(Some(sides), b"VP8L", data, 0)?,
                first: data,
                between: Vec::new(),
                second: &[],
            },
        })
    }

    /// An upper bound of what the package holds beside the pixels it writes to, for a picture that
    /// takes `fixed` without it. A lossless picture's tables are counted as they are found, so a
    /// file that asks for too many is refused before the rest of it is looked at.
    fn package_bytes(&self, fixed: u64, budget: &Budget) -> Result<u64, ImageError> {
        let (width, height) = (self.place.width, self.place.height);
        let pixels = u64::from(width) * u64::from(height);
        match self.bitstream {
            Bitstream::Lossless { data, .. } => {
                let stream = data.get(LOSSLESS_HEAD_BYTES..).unwrap_or_default();
                tables::package_bytes(stream, (width, height), fixed, budget)
            }
            Bitstream::Lossy { data, alpha } => {
                let blocks = u64::from(width.div_ceil(16)) * u64::from(height.div_ceil(16));
                // The planes: 256 bytes of brightness and 128 of colour for each block of 16 by 16.
                let planes = blocks * 384;
                // Its list of blocks, of 21 bytes each, grows by doubling, so for a moment there
                // are three times as many places as blocks. The data is copied, the last part of it
                // by a vector that grows in the same way.
                let reading = blocks * 72 + data.len() as u64 * 3 + MAX_CLAIMED_PARTITION_BYTES;
                let alpha = match alpha.and_then(<[u8]>::split_first) {
                    // Its lossless form is decoded as a whole picture, then copied to one channel.
                    Some((method, stream)) if method & 0x03 == 1 => {
                        let fixed = fixed + planes + pixels * 5;
                        pixels * 5 + tables::package_bytes(stream, (width, height), fixed, budget)?
                    }
                    Some(_) => pixels,
                    None => 0,
                };
                Ok(planes + reading.max(alpha))
            }
        }
    }
}

/// The mark, the sides and the flags before a lossless picture's data.
const LOSSLESS_HEAD_BYTES: usize = 5;

impl<'a> Bitstream<'a> {
    fn from_chunk(
        kind: &[u8; 4],
        data: &'a [u8],
        alpha: Option<&'a [u8]>,
    ) -> Option<Bitstream<'a>> {
        match kind {
            b"VP8 " => Some(Bitstream::Lossy { data, alpha }),
            b"VP8L" => {
                let has_alpha = data.get(4).is_some_and(|flags| flags & 0x10 != 0);
                Some(Bitstream::Lossless { data, has_alpha })
            }
            _ => None,
        }
    }

    /// The sides the picture's own data names, each 1 to 16,384.
    fn sides(&self) -> Result<(u32, u32), ImageError> {
        let sides = match *self {
            Bitstream::Lossy { data, .. } => {
                let &[tag, _, _, 0x9d, 0x01, 0x2a, w0, w1, h0, h1] =
                    data.first_chunk().ok_or(ImageError::Malformed)?
                else {
                    return Err(ImageError::Malformed);
                };
                // A frame that builds on an earlier one is no picture.
                if tag & 1 != 0 {
                    return Err(ImageError::Malformed);
                }
                let side = |low, high| u32::from(u16::from_le_bytes([low, high]) & 0x3fff);
                (side(w0, w1), side(h0, h1))
            }
            Bitstream::Lossless { data, .. } => {
                let &[0x2f, b0, b1, b2, b3] = data.first_chunk().ok_or(ImageError::Malformed)?
                else {
                    return Err(ImageError::Malformed);
                };
                let bits = u32::from_le_bytes([b0, b1, b2, b3]);
                // The version, which is 0.
                if bits >> 29 != 0 {
                    return Err(ImageError::Malformed);
                }
                ((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
            }
        };
        if sides.0 == 0 || sides.1 == 0 {
            return Err(ImageError::Malformed);
        }
        Ok(sides)
    }

    /// The samples the package gives for the file made for it.
    fn layout(&self) -> Samples {
        match self {
            Bitstream::Lossy { alpha: None, .. } => Samples::Rgb,
            Bitstream::Lossless {
                has_alpha: false, ..
            } => Samples::RgbUnused,
            Bitstream::Lossy { .. } | Bitstream::Lossless { .. } => Samples::Rgba,
        }
    }
}

fn layout_bytes(layout: Samples) -> usize {
    if layout == Samples::Rgb { 3 } else { 4 }
}

/// The place and the picture of an animation's frame.
fn open_frame(frame: &[u8]) -> Result<(Place, Bitstream<'_>), ImageError> {
    let &[x0, x1, x2, y0, y1, y2, w0, w1, w2, h0, h1, h2, ..] = frame
        .first_chunk::<FRAME_HEAD_BYTES>()
        .ok_or(ImageError::Malformed)?;
    let place = Place {
        left: 2 * u24([x0, x1, x2]),
        top: 2 * u24([y0, y1, y2]),
        width: 1 + u24([w0, w1, w2]),
        height: 1 + u24([h0, h1, h2]),
    };
    let mut chunks = Chunks {
        rest: &frame[FRAME_HEAD_BYTES..],
    };
    let mut alpha = None;
    while let Some((kind, data)) = chunks.next()? {
        if kind == b"ALPH" {
            alpha = alpha.or(Some(data));
        } else if let Some(bitstream) = Bitstream::from_chunk(kind, data, alpha) {
            return Ok((place, bitstream));
        }
    }
    Err(ImageError::Malformed)
}

/// A file that holds one picture: what is made here, around the data of its one or two chunks.
struct PictureAlone<'a> {
    head: Vec<u8>,
    first: &'a [u8],
    between: Vec<u8>,
    second: &'a [u8],
}

impl PictureAlone<'_> {
    fn pieces(&self) -> [&[u8]; 6] {
        let padding = |data: &[u8]| &[0u8][..data.len() % 2];
        [
            &self.head,
            self.first,
            padding(self.first),
            &self.between,
            self.second,
            padding(self.second),
        ]
    }
}

fn u24([low, middle, high]: [u8; 3]) -> u32 {
    u32::from_le_bytes([low, middle, high, 0])
}

/// A chunk's type and size.
fn chunk_head(kind: &[u8; 4], data: &[u8]) -> Result<Vec<u8>, ImageError> {
    let size = u32::try_from(data.len()).map_err(|_| ImageError::TooLarge)?;
    Ok([&kind[..], &size.to_le_bytes()].concat())
}

/// The start of a file whose first picture chunk is `kind` with `data`, and which has `after` more
/// bytes behind that. With `sides` it has an extended header that names alpha.
fn file_head(
    sides: Option<(u32, u32)>,
    kind: &[u8; 4],
    data: &[u8],
    after: usize,
) -> Result<Vec<u8>, ImageError> {
    let mut chunks = Vec::new();
    if let Some((width, height)) = sides {
        let mut extended = vec![FLAG_ALPHA, 0, 0, 0];
        extended.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
        extended.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
        chunks = chunk_head(b"VP8X", &extended)?;
        chunks.extend_from_slice(&extended);
    }
    chunks.extend_from_slice(&chunk_head(kind, data)?);
    let size = 4 + chunks.len() + data.len() + data.len() % 2 + after;
    let size = u32::try_from(size).map_err(|_| ImageError::TooLarge)?;
    Ok([&b"RIFF"[..], &size.to_le_bytes(), b"WEBP", &chunks].concat())
}
