//! The first frame of a GIF, through `gif`, on the screen the file names. Around the frame, and
//! where it is transparent, the screen is transparent.
//!
//! The blocks are walked here. The package gets the file's head, the frame with the settings that
//! belong to it, and an end, so its readers of comments, profiles and later frames meet no
//! stranger's bytes. It gives palette numbers, a row at a time; the rows of an interlaced frame
//! come out of order, so that frame is held whole, one byte a pixel.

use ::gif::{DecodeOptions, Decoder};
use framebind_core::image::{ImageError, ImageHeader, Zeroizing};

use crate::budget::{Budget, FIXED_WORK_BYTES, zeroed};
use crate::canvas::{Canvas, Samples, canvas_bytes};
use crate::orientation::Orientation;
use crate::pieces::Pieces;

/// The signature and the screen's description.
const HEAD_BYTES: usize = 13;
/// An image block up to its palette: the mark, the place, the sides and the flags.
const FRAME_HEAD_BYTES: usize = 10;
/// A whole block of the settings of the frame after it.
const CONTROL_BYTES: usize = 8;

const EXTENSION: u8 = 0x21;
const IMAGE: u8 = 0x2c;
const END: u8 = 0x3b;

/// A GIF whose screen and first frame's description were read.
pub(crate) struct GifFile<'a> {
    screen: (u32, u32),
    /// Where the frame lies on the screen: left, top.
    place: (u32, u32),
    frame: (u32, u32),
    interlaced: bool,
    /// The file's start, with its palette.
    head: &'a [u8],
    /// The settings of the frame, empty when it has none.
    control: &'a [u8],
    image: &'a [u8],
}

impl<'a> GifFile<'a> {
    /// Walks the blocks to the end of the first frame.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] when there is no whole frame.
    pub(crate) fn open(encoded: &'a [u8]) -> Result<GifFile<'a>, ImageError> {
        Self::walk(encoded).ok_or(ImageError::Malformed)
    }

    fn walk(encoded: &'a [u8]) -> Option<GifFile<'a>> {
        let head = encoded.get(..HEAD_BYTES)?;
        let head = encoded.get(..HEAD_BYTES + palette_bytes(head[10]))?;
        let mut rest = &encoded[head.len()..];
        let mut control = &[][..];
        while *rest.first()? == EXTENSION {
            // Its mark and its label, then its data. One that is not of the length it always has
            // is left out, as other extensions are.
            let after = after_sub_blocks(rest.get(2..)?)?;
            let block = &rest[..rest.len() - after.len()];
            if block.starts_with(&[EXTENSION, 0xf9, 4]) && block.len() == CONTROL_BYTES {
                control = block;
            }
            rest = after;
        }
        let &[IMAGE, x0, x1, y0, y1, w0, w1, h0, h1, flags] =
            rest.first_chunk::<FRAME_HEAD_BYTES>()?
        else {
            return None;
        };
        // The byte after the palette is the size of the first codes.
        let data = rest.get(FRAME_HEAD_BYTES + palette_bytes(flags) + 1..)?;
        let after = after_sub_blocks(data)?;
        let side = |low, high| u32::from(u16::from_le_bytes([low, high]));
        let frame = (side(w0, w1), side(h0, h1));
        Some(GifFile {
            screen: (side(head[6], head[7]), side(head[8], head[9])),
            place: (side(x0, x1), side(y0, y1)),
            frame,
            interlaced: flags & 0x40 != 0,
            head,
            control,
            image: &rest[..rest.len() - after.len()],
        })
    }

    pub(crate) fn stored_sides(&self) -> (u32, u32) {
        self.screen
    }

    /// The screen with the frame on it, scaled to `scaled`.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] for a frame with no pixel and for data that cannot be read or ends
    /// early, [`ImageError::TooManyPixels`] for a frame past the caps of a source, and the
    /// budget's.
    pub(crate) fn decode(
        &self,
        scaled: (u32, u32),
        budget: &Budget,
    ) -> Result<(Zeroizing<Vec<u8>>, bool), ImageError> {
        // A frame may be larger than its screen, and is decoded whole across.
        let pixels = ImageHeader::new(self.frame.0, self.frame.1)?.pixels();
        let width = self.frame.0 as usize;
        let whole_bytes = if self.interlaced { pixels } else { 0 };
        let row_bytes = 5 * width as u64;
        budget.reserve(
            FIXED_WORK_BYTES + whole_bytes + row_bytes + canvas_bytes(self.screen, scaled),
        )?;
        let refused = |_| budget.check().err().unwrap_or(ImageError::Malformed);
        let pieces = [self.head, self.control, self.image, &[END]];
        let options = DecodeOptions::new();
        let mut decoder = options
            .read_info(Pieces::new(&pieces, budget))
            .map_err(refused)?;
        let frame = decoder.next_frame_info().map_err(refused)?;
        let transparent = frame.ok_or(ImageError::Malformed)?.transparent;
        let colors = Colors::new(decoder.palette().map_err(refused)?, transparent);
        let mut canvas = Canvas::new(self.screen, scaled, Orientation::UPRIGHT, None, budget)?;
        let (left, top) = self.place;
        let above = top.min(self.screen.1);
        let shown = self.frame.1.min(self.screen.1 - above);
        for _ in 0..above {
            canvas.row(&[], Samples::Rgba)?;
        }
        let mut rgba = zeroed(4 * width)?;
        if self.interlaced {
            // Within the reserve above.
            let mut whole = zeroed(whole_bytes as usize)?;
            // Not the package's own call for this, which asks nothing before the last row.
            for y in interlaced_order(self.frame.1 as usize) {
                let row = &mut whole[y * width..][..width];
                read_row(&mut decoder, row, budget)?;
            }
            for row in whole.chunks_exact(width).take(shown as usize) {
                colors.write_row(row, &mut rgba);
                canvas.row_from(left, &rgba, Samples::Rgba)?;
            }
        } else {
            let mut row = zeroed(width)?;
            for _ in 0..shown {
                read_row(&mut decoder, &mut row, budget)?;
                colors.write_row(&row, &mut rgba);
                canvas.row_from(left, &rgba, Samples::Rgba)?;
            }
        }
        for _ in above + shown..self.screen.1 {
            canvas.row(&[], Samples::Rgba)?;
        }
        canvas.finish()
    }
}

/// The rows of an interlaced frame in the order the file has them.
fn interlaced_order(height: usize) -> impl Iterator<Item = usize> {
    [(0, 8), (4, 8), (2, 4), (1, 2)]
        .into_iter()
        .flat_map(move |(first, step)| (first..height).step_by(step))
}

/// Fills `row` with the next palette numbers. It asks the budget first.
fn read_row(
    decoder: &mut Decoder<Pieces<'_>>,
    row: &mut [u8],
    budget: &Budget,
) -> Result<(), ImageError> {
    budget.check()?;
    match decoder.fill_buffer(row) {
        Ok(true) => Ok(()),
        // The data ended first.
        Ok(false) | Err(_) => Err(budget.check().err().unwrap_or(ImageError::Malformed)),
    }
}

/// The colour of each palette number; one the palette does not have is transparent.
struct Colors(Zeroizing<Vec<[u8; 4]>>);

impl Colors {
    fn new(palette: &[u8], transparent: Option<u8>) -> Colors {
        let mut colors = Zeroizing::new(vec![[0; 4]; 256]);
        let (known, _) = palette.as_chunks::<3>();
        for (number, (color, &[red, green, blue])) in
            (0..=u8::MAX).zip(colors.iter_mut().zip(known))
        {
            if transparent != Some(number) {
                *color = [red, green, blue, u8::MAX];
            }
        }
        Colors(colors)
    }

    fn write_row(&self, numbers: &[u8], rgba: &mut [u8]) {
        let (pixels, _) = rgba.as_chunks_mut::<4>();
        for (pixel, number) in pixels.iter_mut().zip(numbers) {
            *pixel = self.0[usize::from(*number)];
        }
    }
}

/// The bytes of the palette that a flags byte announces.
fn palette_bytes(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 0x07) + 1)
    }
}

/// What follows the data at the start of `rest`, which comes in blocks with their length before
/// them and ends with an empty one.
fn after_sub_blocks(mut rest: &[u8]) -> Option<&[u8]> {
    loop {
        let (&length, after) = rest.split_first()?;
        rest = after.get(length.into()..)?;
        if length == 0 {
            return Some(rest);
        }
    }
}
