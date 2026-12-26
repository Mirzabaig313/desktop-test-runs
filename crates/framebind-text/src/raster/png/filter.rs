//! The five row filters (PNG specification, 9): each row of the inflated data starts with its
//! filter type, and its bytes are undone in place from the byte one pixel to the left (`a`),
//! the byte above (`b`) and the byte above that one (`c`), all of them 0 off the image.

use std::hint::select_unpredictable;

use super::PngError;

/// The bytes above the first row: all 0, as many as the longest row has.
const NOTHING_ABOVE: [u8; super::MAX_STRIKE_SIDE_PX as usize * 4] =
    [0; super::MAX_STRIKE_SIDE_PX as usize * 4];

/// Undoes the filters of `rows`: rows of a filter byte and `pitch` bytes each (at most 4 bytes
/// a pixel of [`super::MAX_STRIKE_SIDE_PX`]), `step` bytes per pixel (at least 1).
/// [`PngError::Filter`] for a filter type over 4.
pub(super) fn unfilter(rows: &mut [u8], pitch: usize, step: usize) -> Result<(), PngError> {
    let stride = pitch + 1;
    let first_above = NOTHING_ABOVE.get(..pitch).ok_or(PngError::Filter)?;
    let mut start = 0;
    while start + stride <= rows.len() {
        let (done, rest) = rows.split_at_mut(start);
        let above = match done.len().checked_sub(pitch) {
            Some(from) => &done[from..],
            None => first_above,
        };
        let (kind, row) = rest[..stride].split_at_mut(1);
        unfilter_row(kind[0], row, above, step)?;
        start += stride;
    }
    Ok(())
}

/// One row, `above` the row before it (already undone; zeros for the first), as long as it.
fn unfilter_row(kind: u8, row: &mut [u8], above: &[u8], step: usize) -> Result<(), PngError> {
    let first = step.min(row.len());
    match kind {
        0 => {}
        1 if step == 4 => sub_pixels(row),
        1 => {
            for i in step..row.len() {
                row[i] = row[i].wrapping_add(row[i - step]);
            }
        }
        2 => {
            for (byte, &up) in row.iter_mut().zip(above) {
                *byte = byte.wrapping_add(up);
            }
        }
        3 if step == 4 => average_pixels(row, above),
        3 => {
            for i in 0..first {
                row[i] = row[i].wrapping_add(above[i] / 2);
            }
            for i in first..row.len() {
                let mean = (u16::from(row[i - step]) + u16::from(above[i])) / 2;
                row[i] = row[i].wrapping_add(mean as u8);
            }
        }
        4 if step == 4 => paeth_pixels(row, above),
        4 => {
            // With nothing to the left, the predictor is the byte above.
            for i in 0..first {
                row[i] = row[i].wrapping_add(above[i]);
            }
            for i in first..row.len() {
                let predicted = paeth(row[i - step], above[i], above[i - step]);
                row[i] = row[i].wrapping_add(predicted);
            }
        }
        _ => return Err(PngError::Filter),
    }
    Ok(())
}

/// The Paeth predictor (PNG specification, 9.4): of `a`, `b` and `c`, the one nearest to
/// `a + b - c`, ties going to `a`, then `b`.
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let pa = (p - i16::from(a)).abs();
    let pb = (p - i16::from(b)).abs();
    let pc = (p - i16::from(c)).abs();
    // The nearer of `a` and `b` (`a` on a tie), then `c` only if nearer still: the same
    // choice, as selects rather than branches, which a row's bytes mispredict.
    let (nearer, distance) = if pb < pa { (b, pb) } else { (a, pa) };
    if pc < distance { c } else { nearer }
}

/// Paeth for 4 bytes a pixel (RGBA, 8 bits). Clear pixels at the start of the row under clear ones
/// stay clear, and so do those at its end when the pixel before them is: the ground of an emoji,
/// left out.
fn paeth_pixels(row: &mut [u8], above: &[u8]) {
    let (row, above) = (row.as_chunks_mut::<16>(), above.as_chunks::<16>());
    let clear = |(pixels, ups): (&[u8; 16], &[u8; 16])| {
        u128::from_ne_bytes(*pixels) | u128::from_ne_bytes(*ups) == 0
    };
    let fours = || row.0.iter().zip(above.0);
    let start = fours().position(|four| !clear(four)).unwrap_or(row.0.len());
    let end = fours()
        .rposition(|four| !clear(four))
        .map_or(start, |last| last + 1);
    let mut before = paeth_run(
        row.0[start..end].as_flattened_mut(),
        above.0[start..end].as_flattened(),
        [[0; 4]; 2],
    );
    if before != [[0; 4]; 2] {
        before = paeth_run(
            row.0[end..].as_flattened_mut(),
            above.0[end..].as_flattened(),
            before,
        );
    }
    paeth_run(row.1, above.1, before);
}

/// [`paeth_pixels`] for some pixels of a row, a pixel at a time: `before` is the pixel to their left
/// and the one above that, a byte a channel, and so is what it gives. Before the first pixel both
/// are 0, and the predictor of `(0, b, 0)` is `b`, the byte above, as the specification has it.
fn paeth_run(row: &mut [u8], above: &[u8], before: [[i32; 4]; 2]) -> [[i32; 4]; 2] {
    // Each channel's left and corner bytes in plain locals rather than arrays, so a compiler
    // that does not split arrays keeps them in registers; the four chains are independent.
    let [
        [mut l0, mut l1, mut l2, mut l3],
        [mut c0, mut c1, mut c2, mut c3],
    ] = before;
    let pixels = row.as_chunks_mut::<4>().0.iter_mut();
    for (pixel, up) in pixels.zip(above.as_chunks::<4>().0) {
        let (raw, up) = (u32::from_le_bytes(*pixel), u32::from_le_bytes(*up));
        let channel = |k: u32| (up >> (8 * k) & 0xFF) as i32;
        let (u0, u1, u2, u3) = (channel(0), channel(1), channel(2), channel(3));
        l0 = paeth_add(raw, l0, u0, c0);
        l1 = paeth_add(raw >> 8, l1, u1, c1);
        l2 = paeth_add(raw >> 16, l2, u2, c2);
        l3 = paeth_add(raw >> 24, l3, u3, c3);
        *pixel = (l0 | l1 << 8 | l2 << 16 | l3 << 24).to_le_bytes();
        (c0, c1, c2, c3) = (u0, u1, u2, u3);
    }
    [[l0, l1, l2, l3], [c0, c1, c2, c3]]
}

/// The low byte of `raw` plus [`paeth`]'s predictor of `a`, `b` and `c`, all of them bytes, as a
/// byte. Each pixel waits for the `a` of the one before, so what `b` and `c` alone decide is worked
/// out apart: the predictor is `a` unless `a` lies between `b` and `3c - 2b`, and there it is
/// whichever of `b` and `c` is nearer to `a + b - c`, the larger from `half` on.
#[inline(always)]
fn paeth_add(raw: u32, a: i32, b: i32, c: i32) -> i32 {
    let turn = 3 * c - 2 * b;
    let (low, high) = (b.min(turn), b.max(turn));
    // Half of `3c - b`, up when `b` takes the tie at it, else the whole number after it.
    let half = (3 * c - b + 2 - i32::from(b >= c)) >> 1;
    // Selects rather than branches, which a row's bytes mispredict.
    let nearer = select_unpredictable(a >= half, b.max(c), b.min(c));
    let predicted = select_unpredictable((low < a) & (a < high), nearer, a);
    (raw as i32).wrapping_add(predicted) & 0xFF
}

/// Sub for 4 bytes a pixel, a pixel at a time, with the pixel to the left in a local.
fn sub_pixels(row: &mut [u8]) {
    let mut left = [0u8; 4];
    for pixel in row.as_chunks_mut::<4>().0 {
        for c in 0..4 {
            left[c] = pixel[c].wrapping_add(left[c]);
        }
        *pixel = left;
    }
}

/// Average for 4 bytes a pixel, a pixel at a time, with the pixel to the left in a local (0
/// before the first, so the first pixel adds half the byte above, as the specification has it).
fn average_pixels(row: &mut [u8], above: &[u8]) {
    let mut left = [0u16; 4];
    let pixels = row.as_chunks_mut::<4>().0.iter_mut();
    for (pixel, up) in pixels.zip(above.as_chunks::<4>().0) {
        for c in 0..4 {
            let mean = (left[c] + u16::from(up[c])) / 2;
            left[c] = u16::from(pixel[c].wrapping_add(mean as u8));
        }
        *pixel = left.map(|v| v as u8);
    }
}
