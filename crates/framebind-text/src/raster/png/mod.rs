//! `pngward`: the framework's own PNG decoder, which becomes a crate of its own after 0.1.0.
//!
//! It decodes the colour bitmaps of `CBDT` and `sbix` strikes
//! (D-TEXT-11): safe Rust, written from the PNG specification and RFCs 1950 and 1951. A PNG in
//! a font is outside input. Every size is checked before a buffer is made from it: the file's
//! bytes, each chunk's length, the header's width and height against the strike's and the
//! limits, and the two buffers' bytes together; the inflater stops at the image's size.
//!
//! It reads what the target fonts hold (Apple Color Emoji and Noto Color Emoji, read on
//! 2026-12-18): 8-bit RGBA, RGB, grey and grey with alpha, and palettes of 1, 2, 4 and 8 bits
//! with their transparency (Noto stores some flags as palettes of 4 bits). 16-bit samples, grey
//! under 8 bits and interlaced images are refused: no target font has one.

mod chunks;
mod filter;
mod huffman;
mod inflate;
mod rgba;

use crate::raster::wiped::WipedBytes;
use crate::raster::work::Work;

/// What a byte of the file costs, in the units of [`crate::raster::work`]: its CRC-32 and its codes.
const FILE_BYTE_WORK: u64 = 3;

/// What a byte of the image's rows costs: inflated, its Adler-32, unfiltered and wiped.
const ROW_BYTE_WORK: u64 = 1;

/// What a pixel costs that is turned into RGBA from another format.
const CONVERTED_PX_WORK: u64 = 4;

/// The most bytes a strike's PNG may have; a larger one is not decoded. The largest PNG of
/// Apple Color Emoji is 53,185 bytes and of Noto Color Emoji 7,778 (read 2026-12-18).
pub(crate) const MAX_STRIKE_PNG_BYTES: usize = 1 << 20;

/// The widest and tallest a strike's bitmap may be, in pixels: checked from the strike's
/// header before the PNG is read, and from the PNG's own header before any image buffer is
/// made. Apple Color Emoji's largest is 160 by 160, Noto Color Emoji's 136 by 128.
pub(crate) const MAX_STRIKE_SIDE_PX: u32 = 512;

/// The most bytes the decoder's two buffers may hold together: the inflated rows with their
/// filter bytes, and the RGBA. Apple Color Emoji's largest image needs 204,960 (160 by 160
/// RGBA). It bounds the area as [`MAX_STRIKE_SIDE_PX`] bounds each side: an image of 512 by 512
/// RGBA is refused here.
pub(crate) const MAX_STRIKE_DECODE_BYTES: usize = 1 << 20;

/// The DEFLATE blocks a strike's image data may have, before [`EXTRA_BLOCK_EVERY_BYTES`] adds
/// more for a larger image. A block can cost ten bits of input and make its Huffman codes anew,
/// so the count bounds the work of a stream that is all block headers. Apple Color Emoji's PNGs
/// have at most 11, Noto Color Emoji's 9 (read 2026-12-18).
pub(crate) const MAX_STRIKE_DEFLATE_BLOCKS: usize = 64;

/// One more DEFLATE block is allowed for each this many bytes of inflated rows: zlib starts a
/// block each time its symbol buffer fills, every 127 symbols at its smallest `memLevel`, so a
/// strike font an app makes with it still decodes. At the decode bound's 1 MiB that is 1,088
/// blocks.
pub(crate) const EXTRA_BLOCK_EVERY_BYTES: usize = 1024;

/// The most DEFLATE blocks an image of `rows_len` inflated bytes may have.
fn strike_deflate_blocks(rows_len: usize) -> usize {
    MAX_STRIKE_DEFLATE_BLOCKS + rows_len / EXTRA_BLOCK_EVERY_BYTES
}

/// Why a PNG was not decoded. No variant holds a pixel or a byte of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PngError {
    /// More bytes than [`MAX_STRIKE_PNG_BYTES`].
    TooManyBytes,
    /// No PNG signature, or a first chunk that is not the header.
    NotPng,
    /// A chunk past the end of the file or out of order, an unknown critical chunk, or no end.
    Chunk,
    /// A chunk whose CRC-32 differs.
    Crc,
    /// A header field the specification does not allow.
    Header,
    /// A format the target fonts do not use: 16-bit samples, grey under 8 bits, interlacing.
    Unsupported,
    /// A width or height other than the strike's.
    SizeMismatch,
    /// A side over [`MAX_STRIKE_SIDE_PX`].
    TooLarge,
    /// Buffers over [`MAX_STRIKE_DECODE_BYTES`].
    TooMuchMemory,
    /// A missing or malformed palette or transparency chunk, or an index past the palette.
    Palette,
    /// A zlib header, a block, a code or a distance DEFLATE does not allow.
    Deflate,
    /// The image data ends inside the stream.
    Truncated,
    /// The stream ends before the image's last row.
    Short,
    /// The stream holds more than the image.
    Long,
    /// More DEFLATE blocks than the image's size allows ([`MAX_STRIKE_DEFLATE_BLOCKS`],
    /// [`EXTRA_BLOCK_EVERY_BYTES`]).
    TooManyBlocks,
    /// The Adler-32 of the inflated data differs.
    Adler,
    /// A row filter type over 4.
    Filter,
}

/// Whether the CRC-32s, the zlib header's check bits and the Adler-32 are checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Checksums {
    Verify,
    /// Not checked: for the image data's chunks, read again once `chunks::layout` has checked
    /// them, and for the fuzz target, as a fuzzer seldom forges a checksum and with them checked
    /// rarely reaches the inflater, the filters or the colours. [`decode`] checks them.
    Skip,
}

/// How a pixel is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Grey,
    GreyAlpha,
    Rgb,
    Rgba,
    /// Palette indices of 1, 2, 4 or 8 bits.
    Indexed {
        bits: u8,
    },
}

impl Format {
    /// The format of an `IHDR`'s bit depth and colour type.
    fn of(depth: u8, color_type: u8) -> Result<Self, PngError> {
        Ok(match (color_type, depth) {
            (0, 8) => Format::Grey,
            (2, 8) => Format::Rgb,
            (3, 1 | 2 | 4 | 8) => Format::Indexed { bits: depth },
            (4, 8) => Format::GreyAlpha,
            (6, 8) => Format::Rgba,
            (0, 1 | 2 | 4 | 16) | (2 | 4 | 6, 16) => return Err(PngError::Unsupported),
            _ => return Err(PngError::Header),
        })
    }

    /// Bits per pixel.
    fn bits(self) -> usize {
        match self {
            Format::Grey => 8,
            Format::GreyAlpha => 16,
            Format::Rgb => 24,
            Format::Rgba => 32,
            Format::Indexed { bits } => usize::from(bits),
        }
    }
}

/// The PNG `png`, which the strike's header says is `w` by `h` pixels, as straight RGBA in a
/// buffer that wipes itself when dropped. The strike path calls [`decode_with`] with the
/// checksums checked (`raster::strike::png_pixels`); the tests call this.
#[cfg(test)]
pub(crate) fn decode(png: &[u8], w: u32, h: u32) -> Result<WipedBytes, PngError> {
    decode_with(png, w, h, Checksums::Verify, &Work::unbounded())
}

/// [`decode`], with the checksums checked or not, and what it costs counted in `work`. The limits
/// above bound it, so `work` refuses nothing.
pub(crate) fn decode_with(
    png: &[u8],
    w: u32,
    h: u32,
    checksums: Checksums,
    work: &Work,
) -> Result<WipedBytes, PngError> {
    #[cfg(test)]
    DECODES.with(|n| n.set(n.get() + 1));
    if png.len() > MAX_STRIKE_PNG_BYTES {
        return Err(PngError::TooManyBytes);
    }
    work.spend(png.len() as u64 * FILE_BYTE_WORK);
    let layout = stage(Stage::Chunks, || chunks::layout(png, checksums))?;
    let format = header(layout.header, w, h)?;
    let colors = colors(format, layout.palette, layout.transparency)?;
    let (w, h) = (w as usize, h as usize);
    let pitch = (w * format.bits()).div_ceil(8);
    let rows_len = h * (pitch + 1);
    if rows_len + w * h * 4 > MAX_STRIKE_DECODE_BYTES {
        return Err(PngError::TooMuchMemory);
    }
    work.spend(rows_len as u64 * ROW_BYTE_WORK);
    let mut rows = WipedBytes::zeroed(rows_len);
    let data = chunks::ImageData::new(png, layout.data_at);
    stage(Stage::Inflate, || {
        let blocks = strike_deflate_blocks(rows_len);
        inflate::inflate(
            data,
            &mut inflate::Output::new(&mut rows),
            blocks,
            checksums,
            work,
        )
    })?;
    let step = format.bits().div_ceil(8);
    stage(Stage::Unfilter, || filter::unfilter(&mut rows, pitch, step))?;
    if format == Format::Rgba {
        // Already RGBA: the rows' filter bytes are taken out in place, no second buffer.
        stage(Stage::Rgba, || rgba::drop_filter_bytes(&mut rows, pitch));
        return Ok(rows);
    }
    work.spend((w * h) as u64 * CONVERTED_PX_WORK);
    let mut out = WipedBytes::zeroed(w * h * 4);
    stage(Stage::Rgba, || {
        rgba::to_rgba(&rows, pitch, w, format, colors, &mut out)
    })?;
    Ok(out)
}

/// The stages of drawing a strike bitmap, for the glyph-miss benchmark's breakdown.
#[derive(Clone, Copy)]
pub(crate) enum Stage {
    /// The chunk walk with each chunk's CRC-32.
    Chunks,
    /// The inflater, its Adler-32 included.
    Inflate,
    /// The Adler-32 alone.
    Adler,
    Unfilter,
    Rgba,
    /// The scaling of a bitmap drawn at another size than its strike's.
    Resample,
    /// The wipes of the decoder's and the scaling's buffers when they are dropped.
    Wipe,
}

/// Runs one stage; in a test build with [`time_stages`] on, adds its time to the stage's total
/// on this thread ([`stage_times`]).
#[inline]
pub(crate) fn stage<R>(which: Stage, f: impl FnOnce() -> R) -> R {
    #[cfg(test)]
    if TIMING.get() {
        let start = std::time::Instant::now();
        let result = f();
        STAGE_NS.with(|s| {
            let mut totals = s.get();
            totals[which as usize] += start.elapsed().as_nanos() as u64;
            s.set(totals);
        });
        return result;
    }
    let _ = which;
    f()
}

#[cfg(test)]
thread_local! {
    /// Nanoseconds spent in each [`Stage`] on this thread.
    static STAGE_NS: std::cell::Cell<[u64; 7]> = const { std::cell::Cell::new([0; 7]) };
    /// Whether [`stage`] times the stages on this thread: off by default, so a timing of the
    /// whole decode does not include the clock reads.
    static TIMING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Turns the timing of each [`Stage`] on this thread on or off.
#[cfg(test)]
pub(crate) fn time_stages(on: bool) {
    TIMING.set(on);
}

/// The nanoseconds this thread spent in each [`Stage`] since the last call, in the enum's order;
/// the totals restart at 0.
#[cfg(test)]
pub(crate) fn stage_times() -> [u64; 7] {
    STAGE_NS.with(|s| s.replace([0; 7]))
}

/// The format of the 13-byte header `ihdr`, whose size must be `w` by `h`, each side from 1 to
/// [`MAX_STRIKE_SIDE_PX`]. Compression and filter methods other than 0, an interlace method
/// over 1, and a depth the colour type does not have are refused as [`PngError::Header`].
fn header(ihdr: &[u8], w: u32, h: u32) -> Result<Format, PngError> {
    let Ok(ihdr) = <&[u8; 13]>::try_from(ihdr) else {
        return Err(PngError::Header);
    };
    let width = u32::from_be_bytes([ihdr[0], ihdr[1], ihdr[2], ihdr[3]]);
    let height = u32::from_be_bytes([ihdr[4], ihdr[5], ihdr[6], ihdr[7]]);
    let [depth, color_type, compression, filter, interlace] =
        [ihdr[8], ihdr[9], ihdr[10], ihdr[11], ihdr[12]];
    if width == 0 || height == 0 || compression != 0 || filter != 0 || interlace > 1 {
        return Err(PngError::Header);
    }
    let format = Format::of(depth, color_type)?;
    if width > MAX_STRIKE_SIDE_PX || height > MAX_STRIKE_SIDE_PX {
        return Err(PngError::TooLarge);
    }
    if (width, height) != (w, h) {
        return Err(PngError::SizeMismatch);
    }
    if interlace == 1 {
        return Err(PngError::Unsupported);
    }
    Ok(format)
}

/// The palette's entries and their alphas, for an indexed image: a palette is needed, of 1 to
/// 2^depth entries of 3 bytes, and a transparency chunk of at most one alpha per entry. Empty
/// for the other formats, whose palette (a suggestion) and colour key are not read.
fn colors<'a>(
    format: Format,
    palette: Option<&'a [u8]>,
    transparency: Option<&'a [u8]>,
) -> Result<(&'a [u8], &'a [u8]), PngError> {
    let Format::Indexed { bits } = format else {
        return Ok((&[], &[]));
    };
    let Some(palette) = palette else {
        return Err(PngError::Palette);
    };
    let entries = palette.len() / 3;
    let alphas = transparency.unwrap_or_default();
    if !palette.len().is_multiple_of(3)
        || entries == 0
        || entries > 1 << bits
        || alphas.len() > entries
    {
        return Err(PngError::Palette);
    }
    Ok((palette, alphas))
}

#[cfg(test)]
thread_local! {
    /// How many PNGs this thread started to decode.
    static DECODES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The PNGs this thread started to decode.
#[cfg(test)]
pub(crate) fn decodes() -> u64 {
    DECODES.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) mod tests;
