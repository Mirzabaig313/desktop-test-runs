//! The scaling against [`by_pixel`], swash's own loops ported a pixel at a time (the notice at the
//! head of `resample/mod.rs` covers them): the same bytes for every size and image.

use super::{MAX_WEIGHTS, SUPPORT, filter, mitchell};

/// One pass of swash's `sample_dir`: each of `lines` lines of `width` pixels of `from` to
/// `new_width` pixels, a pixel at `along * at.0 + line * at.1` bytes.
fn pass(
    from: &[u8],
    (width, lines, new_width): (u32, u32, u32),
    read: (usize, usize),
    write: (usize, usize),
) -> Vec<u8> {
    let mut to = vec![0; new_width as usize * lines as usize * 4];
    let ratio = width as f32 / new_width as f32;
    let sratio = ratio.max(1.0);
    let src_support = SUPPORT * sratio;
    let isratio = 1.0 / sratio;
    for outx in 0..new_width {
        let inx = (outx as f32 + 0.5) * ratio;
        let left = ((inx - src_support).floor() as i32).max(0);
        let mut left = left.min(width as i32 - 1);
        let right = ((inx + src_support).ceil() as i32).max(left + 1);
        let mut right = right.min(width as i32);
        let inx = inx - 0.5;
        while right - left > MAX_WEIGHTS as i32 {
            right -= 1;
            left += 1;
        }
        let weights: Vec<f32> = (left..right)
            .map(|i| filter((i as f32 - inx) * isratio))
            .collect();
        let mut sum = 0.0;
        for w in &weights {
            sum += w;
        }
        let isum = 1.0 / sum;
        for line in 0..lines as usize {
            let mut accum = [0f32; 4];
            for (i, &w) in (left as usize..).zip(&weights) {
                let at = i * read.0 + line * read.1;
                let p: [f32; 4] = std::array::from_fn(|c| f32::from(from[at + c]) * (1.0 / 255.0));
                for c in 0..3 {
                    accum[c] += p[c] * w * p[3];
                }
                accum[3] += p[3] * w;
            }
            if accum[3] != 0.0 {
                let a = 1.0 / accum[3];
                accum = [accum[0] * a, accum[1] * a, accum[2] * a, accum[3] * isum];
            }
            let at = outx as usize * write.0 + line * write.1;
            for c in 0..4 {
                to[at + c] = (accum[c] * 255.0) as u8;
            }
        }
    }
    to
}

/// `image` scaled as swash scales it: across, then down.
fn by_pixel(image: &[u8], (w, h): (u32, u32), (to_w, to_h): (u32, u32)) -> Vec<u8> {
    let (row, to_row) = (w as usize * 4, to_w as usize * 4);
    let across = pass(image, (w, h, to_w), (4, row), (4, to_row));
    pass(&across, (h, to_w, to_h), (to_row, 4), (to_row, 4))
}

/// Pixels that differ from one another, with `clear` of every 8 stretches of the image clear
/// (their colours left in), some half clear and the rest opaque.
fn image(w: u32, h: u32, clear: u32) -> Vec<u8> {
    let mut state = w * 7919 + h * 31 + clear;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 24
    };
    let mut pixels = Vec::new();
    let mut alphas = (0, 0);
    for _ in 0..w * h {
        if alphas.0 == 0 {
            let kind = next() % 8;
            alphas = (next() % 23 + 1, if kind < clear { 0 } else { kind });
        }
        alphas.0 -= 1;
        let alpha = match alphas.1 {
            0 => 0,
            7 => next() as u8,
            _ => 255,
        };
        pixels.extend([next() as u8, next() as u8, next() as u8, alpha]);
    }
    pixels
}

#[test]
fn scaled_images_have_swashs_bytes() {
    // Square and not, up and down, sides that are no multiple of four, and windows of more
    // than 64 pixels, which are cut and leave pixels out.
    let sizes = [
        ((20, 20), (17, 17)),
        ((52, 52), (51, 51)),
        ((96, 96), (72, 72)),
        ((136, 128), (68, 64)),
        ((13, 9), (21, 40)),
        ((7, 30), (6, 1)),
        ((1, 1), (5, 3)),
        ((3, 2), (1, 1)),
        ((300, 5), (9, 2)),
        ((200, 170), (2, 3)),
    ];
    for (from, to) in sizes {
        for clear in [0, 3, 7, 8] {
            let image = image(from.0, from.1, clear);
            let scaled = mitchell(&image, from.0, from.1, to.0, to.1);
            let want = by_pixel(&image, from, to);
            assert!(*scaled == *want, "{from:?} to {to:?}, clear {clear}");
        }
    }
}

/// One painted pixel, at each place of a row and of a column: the clear pixels around it are left
/// out, and the windows it falls between as well.
#[test]
fn a_lone_pixel_has_swashs_bytes() {
    for (len, to) in [(37, 29), (12, 30), (260, 3)] {
        for at in 0..len {
            let mut image = vec![0; len as usize * 4];
            image[at as usize * 4..][..4].copy_from_slice(&[250, 90, 7, 201]);
            for (from, to) in [((len, 1), (to, 1)), ((1, len), (1, to))] {
                let scaled = mitchell(&image, from.0, from.1, to.0, to.1);
                let want = by_pixel(&image, from, to);
                assert!(*scaled == *want, "{from:?} to {to:?}, pixel {at}");
            }
        }
    }
}
