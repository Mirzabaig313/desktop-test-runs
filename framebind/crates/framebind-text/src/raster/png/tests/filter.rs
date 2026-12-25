//! The row filters against the specification's own words, a byte at a time.

use crate::raster::png::PngError;
use crate::raster::png::filter::unfilter;

/// `rows` with their filters undone as the specification says (9.2): each byte from the ones to
/// the left, above and above that one, 0 off the image.
fn by_byte(rows: &[u8], pitch: usize, step: usize) -> Vec<u8> {
    let mut out = rows.to_vec();
    let stride = pitch + 1;
    for start in (0..rows.len()).step_by(stride) {
        for i in 0..pitch {
            let at = start + 1 + i;
            let left = |at: usize| {
                if i < step {
                    0
                } else {
                    i32::from(out[at - step])
                }
            };
            let above = |at: usize| {
                if start == 0 {
                    0
                } else {
                    i32::from(out[at - stride])
                }
            };
            let a = left(at);
            let b = above(at);
            let c = if start == 0 { 0 } else { left(at - stride) };
            let p = a + b - c;
            let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
            let paeth = if pa <= pb && pa <= pc {
                a
            } else if pb <= pc {
                b
            } else {
                c
            };
            let predicted = [0, a, b, (a + b) / 2, paeth][usize::from(rows[start])];
            out[at] = out[at].wrapping_add(predicted as u8);
        }
    }
    out
}

/// Rows of every filter, with stretches of zeros as clear pixels have them (at the start, in the
/// middle and at the end of rows, over clear and over painted ones), of widths that are and are
/// not a multiple of four pixels.
#[test]
fn filters_are_undone_as_the_specification_says() {
    let mut state = 1u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 24
    };
    for (step, w) in [(4usize, 48usize), (4, 33), (4, 3), (4, 1), (3, 21), (1, 40)] {
        let pitch = w * step;
        for round in 0..40 {
            let mut rows = Vec::new();
            for row in 0..12u32 {
                rows.push(if round % 2 == 0 {
                    4
                } else {
                    (next() % 5) as u8
                });
                let (from, to) = (next() as usize % (w + 1), next() as usize % (w + 1));
                let (few, painted) = (next() % 2 == 0, (row + round) % 5 != 0);
                for i in 0..pitch {
                    let inside = (from..to).contains(&(i / step));
                    let byte = if few { next() % 5 } else { next() };
                    rows.push(if inside && painted { byte as u8 } else { 0 });
                }
            }
            let want = by_byte(&rows, pitch, step);
            let mut got = rows;
            assert_eq!(unfilter(&mut got, pitch, step), Ok::<(), PngError>(()));
            assert!(got == want, "{step} bytes, {w} wide, round {round}");
        }
    }
}
