// Ported from swash 0.2.10, `src/scale/bitmap/mod.rs` (`resize`, `resample`, `sample_dir`,
// `mitchell`), the four-channel Mitchell path only. Copyright (c) 2020 Chad Brokaw. Used under
// the MIT licence (swash is Apache-2.0 OR MIT).
//
// Permission is hereby granted, free of charge, to any person obtaining a copy of this
// software and associated documentation files (the "Software"), to deal in the Software
// without restriction, including without limitation the rights to use, copy, modify, merge,
// publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons
// to whom the Software is furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all copies or
// substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED,
// INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR
// PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE
// FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
// DEALINGS IN THE SOFTWARE.

//! A strike bitmap scaled to the size drawn, as swash scaled it, so a scaled emoji keeps the
//! pixels it had: the Mitchell filter (B = C = 1/3, its weights taken as absolute values), in
//! two passes (across, then down) through an 8-bit buffer, each output channel truncated. Colour
//! is weighted by alpha, so the transparent edge of an image does not darken its colours.

use crate::raster::wiped::WipedBytes;

/// The filter reaches this many source pixels on each side, at a scale of 1 or more.
const SUPPORT: f32 = 2.0;

/// The most source pixels one output pixel reads in a pass; swash trims a wider window evenly
/// from both ends.
const MAX_WEIGHTS: usize = 64;

/// Each byte value over 255, as swash's `byte as f32 * (1.0 / 255.0)` gives it (worked out at
/// compile time, the same `f32` operations), so a pass looks a channel up instead.
const UNIT: [f32; 256] = unit_table();

const fn unit_table() -> [f32; 256] {
    let s = 1.0 / 255.0;
    let mut table = [0f32; 256];
    let mut b = 0;
    while b < 256 {
        table[b] = b as f32 * s;
        b += 1;
    }
    table
}

/// Where a pass reads or writes its pixels in a buffer of RGBA bytes: the pixel at place
/// `along` of line `line` starts at `along * along + line * line`.
#[derive(Clone, Copy)]
struct Layout {
    along: usize,
    line: usize,
}

/// `image`, `w` by `h` pixels of straight RGBA, scaled to `to_w` by `to_h` (each at least 1),
/// as straight RGBA. The pass between the two is wiped when it is dropped, as the result is.
pub(super) fn mitchell(image: &[u8], w: u32, h: u32, to_w: u32, to_h: u32) -> WipedBytes {
    let row = |width: u32| width as usize * 4;
    let mut across = WipedBytes::zeroed(row(to_w) * h as usize);
    // Across: each of the `h` rows of `w` pixels to `to_w` pixels.
    sample_dir(
        (
            image,
            Layout {
                along: 4,
                line: row(w),
            },
        ),
        (w, h, to_w),
        (
            &mut across,
            Layout {
                along: 4,
                line: row(to_w),
            },
        ),
    );
    let mut out = WipedBytes::zeroed(row(to_w) * to_h as usize);
    // Down: each of the `to_w` columns of `h` pixels to `to_h` pixels.
    sample_dir(
        (
            &across,
            Layout {
                along: row(to_w),
                line: 4,
            },
        ),
        (h, to_w, to_h),
        (
            &mut out,
            Layout {
                along: row(to_w),
                line: 4,
            },
        ),
    );
    out
}

/// One pass: each of `lines` lines of `width` pixels of `from` resampled to `new_width` pixels
/// in `to`. Each output channel is the swash filter's sum in the same order of `f32`
/// operations, truncated to a byte (a value past 1 saturates).
fn sample_dir(
    (from, read): (&[u8], Layout),
    (width, lines, new_width): (u32, u32, u32),
    (to, write): (&mut [u8], Layout),
) {
    let mut weights = [0f32; MAX_WEIGHTS];
    let ratio = width as f32 / new_width as f32;
    let sratio = ratio.max(1.0);
    let src_support = SUPPORT * sratio;
    let isratio = 1.0 / sratio;
    for outx in 0..new_width {
        let inx = (outx as f32 + 0.5) * ratio;
        let left = (inx - src_support).floor() as i32;
        let mut left = left.max(0).min(width as i32 - 1) as usize;
        let right = (inx + src_support).ceil() as i32;
        let mut right = right.max(left as i32 + 1).min(width as i32) as usize;
        let inx = inx - 0.5;
        while right - left > MAX_WEIGHTS {
            right -= 1;
            left += 1;
        }
        let mut sum = 0.0;
        for (slot, i) in weights.iter_mut().zip(left..right) {
            let w = filter((i as f32 - inx) * isratio);
            *slot = w;
            sum += w;
        }
        let isum = 1.0 / sum;
        let weights = &weights[..right - left];
        for line in 0..lines as usize {
            let start = left * read.along + line * read.line;
            let accum = accumulate(from, start, read.along, weights, isum);
            let at = outx as usize * write.along + line * write.line;
            if let Some(pixel) = to.get_mut(at..at + 4) {
                for (byte, channel) in pixel.iter_mut().zip(accum) {
                    *byte = (channel * 255.0) as u8;
                }
            }
        }
    }
}

/// The weighted sum of the pixels of `from` from `start` on, `step` bytes apart, one per weight:
/// colour weighted by alpha then divided by the alpha's sum, alpha divided by the weights' sum
/// (`isum`), as swash's `sample_dir` makes them.
#[inline(always)]
fn accumulate(from: &[u8], start: usize, step: usize, weights: &[f32], isum: f32) -> [f32; 4] {
    // Four plain sums rather than an array, so a compiler that does not split arrays keeps them
    // in registers.
    let (mut red, mut green, mut blue, mut alpha) = (0f32, 0f32, 0f32, 0f32);
    for (i, &w) in weights.iter().enumerate() {
        let at = start + i * step;
        let Some(&[r, g, b, a]) = from.get(at..at + 4).and_then(|p| p.first_chunk()) else {
            break;
        };
        let (r, g, b, a) = (
            UNIT[usize::from(r)],
            UNIT[usize::from(g)],
            UNIT[usize::from(b)],
            UNIT[usize::from(a)],
        );
        red += r * w * a;
        green += g * w * a;
        blue += b * w * a;
        alpha += a * w;
    }
    if alpha != 0.0 {
        let a = 1.0 / alpha;
        return [red * a, green * a, blue * a, alpha * isum];
    }
    [red, green, blue, alpha]
}

/// Mitchell and Netravali's filter with B = C = 1/3, as an absolute value.
fn filter(x: f32) -> f32 {
    let x = x.abs();
    if x < 1.0 {
        ((16.0 + x * x * (21.0 * x - 36.0)) / 18.0).abs()
    } else if x < 2.0 {
        ((32.0 + x * (-60.0 + x * (36.0 - 7.0 * x))) / 18.0).abs()
    } else {
        0.0
    }
}
