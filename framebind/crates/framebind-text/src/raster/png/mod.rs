//! A PNG decoder for the colour bitmaps of `CBDT` and `sbix` strikes, in safe Rust.
//!
//! A PNG in a font is outside input. Every size is checked before a buffer is made from it, and the
//! inflater stops at the image's size.
//!
//! It reads 8-bit RGBA, RGB, grey and grey with alpha, and palettes of 1, 2, 4 and 8 bits with
//! transparency, which is what Apple Color Emoji and Noto Color Emoji hold. 16-bit samples, grey
//! under 8 bits and interlaced images are refused.

mod chunks;
mod filter;
mod huffman;
mod inflate;
mod rgba;

use crate::raster::wiped::WipedBytes;
use crate::raster::work::Work;

/// Cost of a byte of the file, in units of [`crate::raster::work`]: its CRC-32 and its codes.
const FILE_BYTE_WORK: u64 = 3;

/// Cost of a byte of the image's rows: inflate, Adler-32, unfilter and wipe.
const ROW_BYTE_WORK: u64 = 1;

/// Cost of a pixel converted to RGBA from another format.
const CONVERTED_PX_WORK: u64 = 4;

/// Most bytes of a strike's PNG. The largest of Apple Color Emoji has 53,185.
pub(crate) const MAX_STRIKE_PNG_BYTES: usize = 1 << 20;

/// Largest side of a strike's bitmap, in pixels. Apple Color Emoji's largest is 160 by 160.
pub(crate) const MAX_STRIKE_SIDE_PX: u32 = 512;

/// Most bytes of the inflated rows and the RGBA together. This bounds the area: 512 by 512 RGBA is
/// refused.
pub(crate) const MAX_STRIKE_DECODE_BYTES: usize = 1 << 20;

/// DEFLATE blocks allowed for any image. A block can cost ten bits of input and make its Huffman
/// codes anew, so a stream of block headers must be bounded. Apple Color Emoji's PNGs have at most
/// 11.
pub(crate) const MAX_STRIKE_DEFLATE_BLOCKS: usize = 64;

/// One more block is allowed for each this many bytes of inflated rows. zlib starts a block every
/// 127 symbols at its smallest `memLevel`, and such a file must still decode.
pub(crate) const EXTRA_BLOCK_EVERY_BYTES: usize = 1024;

/// Most DEFLATE blocks of an image of `rows_len` inflated bytes.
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
    Crc,
    /// A header field the specification does not allow.
    Header,
    /// 16-bit samples, grey under 8 bits, or interlacing.
    Unsupported,
    SizeMismatch,
    TooLarge,
    /// Buffers over [`MAX_STRIKE_DECODE_BYTES`].
    TooMuchMemory,
    /// A missing or malformed palette or transparency chunk, or an index past the palette.
    Palette,
    /// A zlib header, block, code or distance that DEFLATE does not allow.
    Deflate,
    /// The image data ends inside the stream.
    Truncated,
    /// The stream ends before the image's last row.
    Short,
    /// The stream holds more than the image.
    Long,
    /// More DEFLATE blocks than the image's size allows.
    TooManyBlocks,
    Adler,
    /// A row filter type over 4.
    Filter,
}

/// Whether the CRC-32s, the zlib header's check bits and the Adler-32 are checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Checksums {
    Verify,
    /// For chunks that were checked before, and for the fuzz target, which would seldom get past a
    /// checksum.
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Grey,
    GreyAlpha,
    Rgb,
    Rgba,
    Indexed { bits: u8 },
}

impl Format {
    /// From an `IHDR`'s bit depth and colour type.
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

/// [`decode_with`] with the checksums checked and unbounded work.
#[cfg(test)]
pub(crate) fn decode(png: &[u8], w: u32, h: u32) -> Result<WipedBytes, PngError> {
    decode_with(png, w, h, Checksums::Verify, &Work::unbounded())
}

/// Decodes `png`, which the strike says is `w` by `h` pixels, to straight RGBA. The cost is counted
/// in `work`, which refuses nothing: the limits above bound it.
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
        // Already RGBA, so no second buffer is needed.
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

/// The stages of drawing a strike bitmap, timed by the glyph-miss benchmark.
#[derive(Clone, Copy)]
pub(crate) enum Stage {
    /// With each chunk's CRC-32.
    Chunks,
    /// With the Adler-32.
    Inflate,
    Adler,
    Unfilter,
    Rgba,
    /// Scaling to another size than the strike's.
    Resample,
    Wipe,
}

/// Runs one stage. With [`time_stages`] on, a test build adds its time to [`stage_times`].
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
    static STAGE_NS: std::cell::Cell<[u64; 7]> = const { std::cell::Cell::new([0; 7]) };
    /// Off by default, so that timing the whole decode does not include the clock reads.
    static TIMING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn time_stages(on: bool) {
    TIMING.set(on);
}

/// The nanoseconds per [`Stage`] on this thread since the last call, in the enum's order.
#[cfg(test)]
pub(crate) fn stage_times() -> [u64; 7] {
    STAGE_NS.with(|s| s.replace([0; 7]))
}

/// Checks the 13-byte header and returns the pixel format. The size must be `w` by `h`.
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

/// The palette's entries and their alphas. Empty for a format that is not indexed, whose palette
/// and colour key are not read.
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
    static DECODES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn decodes() -> u64 {
    DECODES.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) mod tests;
