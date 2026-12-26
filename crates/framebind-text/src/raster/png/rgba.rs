//! Unfiltered rows to straight RGBA, 8 bits a channel, as swash gave a strike's pixels: grey
//! repeated in red, green and blue, opaque unless the image has alpha; a palette entry with the
//! alpha of its transparency entry, opaque past the transparency chunk's end. The colour key of
//! a grey or RGB image is not read, nor are colour space chunks.

use super::{Format, PngError};
use crate::raster::wiped::WipedBytes;

/// The pixels of `rows` (each a filter byte and `pitch` bytes, `w` pixels of `format`) written to
/// `out` as RGBA, 4 bytes for each. [`PngError::Palette`] for an index past the palette.
pub(super) fn to_rgba(
    rows: &[u8],
    pitch: usize,
    w: usize,
    format: Format,
    (palette, alphas): (&[u8], &[u8]),
    out: &mut [u8],
) -> Result<(), PngError> {
    let rows = rows.chunks_exact(pitch + 1).map(|row| &row[1..]);
    let rows = rows.zip(out.chunks_exact_mut(w * 4));
    let rows = rows.map(|(row, out)| (row, out.as_chunks_mut::<4>().0));
    match format {
        Format::Grey => rows.for_each(|(row, out)| expand(row, out, |[v]| [v, v, v, 255])),
        Format::GreyAlpha => rows.for_each(|(row, out)| expand(row, out, |[v, a]| [v, v, v, a])),
        Format::Rgb => rows.for_each(|(row, out)| expand(row, out, |[r, g, b]| [r, g, b, 255])),
        Format::Rgba => rows.for_each(|(row, out)| expand(row, out, |pixel| pixel)),
        Format::Indexed { bits } => {
            let entries = palette_entries(palette, alphas);
            let entries = entries.as_chunks::<4>().0;
            // The largest index is checked once, after the last row.
            let mut largest = 0;
            for (row, out) in rows {
                for (x, out) in out.iter_mut().enumerate() {
                    let index = match bits {
                        8 => usize::from(row[x]),
                        _ => palette_index(row, x, bits),
                    };
                    largest = largest.max(index);
                    *out = entries.get(index).copied().unwrap_or_default();
                }
            }
            if largest >= palette.len() / 3 {
                return Err(PngError::Palette);
            }
        }
    }
    Ok(())
}

/// Each pixel of `row`, `N` bytes, as the RGBA `color` makes of it.
#[inline(always)]
fn expand<const N: usize>(row: &[u8], out: &mut [[u8; 4]], color: impl Fn([u8; N]) -> [u8; 4]) {
    for (out, &pixel) in out.iter_mut().zip(row.as_chunks::<N>().0) {
        *out = color(pixel);
    }
}

/// The entries of `palette` as RGBA, with their `alphas`: opaque past the last of those. At most
/// 256 of them; wiped when dropped, as they are pixels of the image.
fn palette_entries(palette: &[u8], alphas: &[u8]) -> WipedBytes {
    let mut entries = WipedBytes::zeroed(palette.len() / 3 * 4);
    let alphas = alphas.iter().copied().chain(std::iter::repeat(255));
    let colors = palette.as_chunks::<3>().0.iter().zip(alphas);
    for (entry, (&[r, g, b], a)) in entries.as_chunks_mut::<4>().0.iter_mut().zip(colors) {
        *entry = [r, g, b, a];
    }
    entries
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
