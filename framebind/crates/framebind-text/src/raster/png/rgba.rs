//! Unfiltered rows to straight RGBA, 8 bits a channel, as swash gave a strike's pixels: grey
//! repeated in red, green and blue, opaque unless the image has alpha; a palette entry with the
//! alpha of its transparency entry, opaque past the transparency chunk's end. The colour key of
//! a grey or RGB image is not read, nor are colour space chunks.

use super::{Format, PngError};
use crate::raster::wiped::WipedBytes;

/// The pixels of `rows` (each a filter byte and `pitch` bytes, `w` pixels of `format`) appended
/// to `out` as RGBA. [`PngError::Palette`] for an index past the palette.
pub(super) fn to_rgba(
    rows: &[u8],
    pitch: usize,
    w: usize,
    format: Format,
    palette: &[u8],
    alphas: &[u8],
    out: &mut WipedBytes,
) -> Result<(), PngError> {
    for row in rows.chunks_exact(pitch + 1) {
        let row = &row[1..];
        for x in 0..w {
            let pixel = match format {
                Format::Grey => [row[x], row[x], row[x], 255],
                Format::GreyAlpha => [row[2 * x], row[2 * x], row[2 * x], row[2 * x + 1]],
                Format::Rgb => [row[3 * x], row[3 * x + 1], row[3 * x + 2], 255],
                Format::Rgba => [row[4 * x], row[4 * x + 1], row[4 * x + 2], row[4 * x + 3]],
                Format::Indexed { bits } => {
                    let index = palette_index(row, x, bits);
                    let at = index * 3;
                    let Some(&[r, g, b]) = palette.get(at..at + 3).and_then(|e| e.first_chunk())
                    else {
                        return Err(PngError::Palette);
                    };
                    [r, g, b, alphas.get(index).copied().unwrap_or(255)]
                }
            };
            if !out.extend(&pixel) {
                return Err(PngError::Long);
            }
        }
    }
    Ok(())
}

/// Takes the filter byte out of the front of each of `rows`' rows (each a filter byte and
/// `pitch` bytes), moving the pixels left in place, and drops the bytes left over at the end,
/// wiped: an RGBA image's rows become its pixels with no second buffer.
pub(super) fn drop_filter_bytes(rows: &mut WipedBytes, pitch: usize) {
    let count = rows.len() / (pitch + 1);
    for r in 0..count {
        let from = r * (pitch + 1) + 1;
        rows.copy_within(from..from + pitch, r * pitch);
    }
    rows.truncate(count * pitch);
}

/// The palette index of pixel `x` of `row`, `bits` (1, 2, 4 or 8) a pixel, the first pixel of a
/// byte in its high bits.
fn palette_index(row: &[u8], x: usize, bits: u8) -> usize {
    let bits = usize::from(bits);
    let bit = x * bits;
    let shift = 8 - bits - bit % 8;
    usize::from(row[bit / 8] >> shift) & ((1 << bits) - 1)
}
