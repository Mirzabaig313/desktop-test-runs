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

//! Scales a strike bitmap as swash does: the Mitchell filter (B = C = 1/3, weights as absolute
//! values), across then down, with every value truncated to a byte in between. Colour is weighted
//! by alpha, so transparent edges do not darken it.
//!
//! A source row is scaled across when the first output row needs it and kept while one still does.
//! Both passes skip the clear ends of a row. The order of the `f32` operations is swash's, so the
//! bytes are the same.

use std::ops::Range;

use super::png::{Stage, stage};
use crate::atlas::wipe;
use crate::raster::wiped::WipedBytes;

/// The filter's reach in source pixels on each side, at a scale of 1 or more.
const SUPPORT: f32 = 2.0;

/// Most source pixels per output pixel in a pass. A wider window is trimmed evenly from both ends.
const MAX_WEIGHTS: usize = 64;

/// Cost of a pixel that a pass writes, in units of [`crate::raster::work`].
const WRITTEN_PX_WORK: u64 = 2;

/// Cost of each source pixel read for it.
const READ_PX_WORK: u64 = 1;

const BYTE_UNIT: f32 = 1.0 / 255.0;

const LANES: usize = 4;

/// The pixels that one step of [`weighted_sum`] adds. The room of a window is a multiple of it.
const STEP: usize = 4;

/// Four pixels as planes (red, green, blue, alpha), so that the loops over a row vectorise.
type Block = [[f32; LANES]; 4];

/// A source pixel over 255, and what each channel is weighted by: the alpha three times, and 1.
type Source = [[f32; 4]; 2];

/// Scales `image`, `w` by `h` pixels of straight RGBA, to `to_w` by `to_h` (each at least 1).
pub(super) fn mitchell(image: &[u8], w: u32, h: u32, to_w: u32, to_h: u32) -> WipedBytes {
    let across = Windows::new(w, to_w);
    let other = (w, to_w) != (h, to_h);
    let down = other.then(|| Windows::new(h, to_h));
    let down = down.as_ref().unwrap_or(&across);
    let (w, to_w) = (w as usize, to_w as usize);
    let (padded_w, blocks) = (w + across.room, to_w.div_ceil(LANES));
    let row_floats = 4 * LANES * blocks;
    let mut floats = Floats(vec![0.0; 8 * padded_w + row_floats * (down.longest + 2)]);
    let (source, scaled) = floats.0.split_at_mut(8 * padded_w);
    let (across_sums, scaled) = scaled.split_at_mut(row_floats);
    let scaled = scaled.as_chunks_mut().0.as_chunks_mut().0;
    let (down_sums, kept) = scaled.split_at_mut(blocks);
    let mut rows = Rows {
        across: &across,
        source: source.as_chunks_mut().0.as_chunks_mut().0,
        scaled: 0..0,
        sums: across_sums.as_chunks_mut().0,
        kept,
        drawn: [const { 0..0 }; MAX_WEIGHTS],
        held: down.longest,
        blocks,
    };
    let mut out = WipedBytes::zeroed(to_w * to_h as usize * 4);
    let mut next = 0;
    let weights = down.weights[..down.each.len() * down.room].chunks_exact(down.room);
    let windows = down.each.iter().zip(weights.zip(down.over_sums()));
    for ((window, weights), out_row) in windows.zip(out.chunks_exact_mut(4 * to_w)) {
        for y in next.max(window.start)..window.end {
            rows.scale(y, &image[y * w * 4..(y + 1) * w * 4]);
        }
        next = window.end;
        rows.blend(window, weights, down_sums, out_row);
    }
    out
}

/// The cost of [`mitchell`] for these sizes, in units of [`crate::raster::work`].
pub(super) fn mitchell_work(w: u32, h: u32, to_w: u32, to_h: u32) -> u64 {
    let pass = |from: u32, to: u32, lines: u32| {
        let reach = (2.0 * SUPPORT * (from as f32 / to as f32).max(1.0)).ceil() as u64;
        let read = (reach + 1).min(MAX_WEIGHTS as u64).min(u64::from(from));
        u64::from(to) * u64::from(lines) * (WRITTEN_PX_WORK + read * READ_PX_WORK)
    };
    pass(w, to_w, h) + pass(h, to_h, to_w)
}

/// Floats made of pixels, zeroed when dropped.
struct Floats(Vec<f32>);

impl Drop for Floats {
    fn drop(&mut self) {
        stage(Stage::Wipe, || wipe(&mut self.0));
    }
}

/// The source pixels each output pixel of a pass reads, and their weights. The ends of the windows
/// never go back.
struct Windows {
    each: Vec<Range<usize>>,
    /// `room` weights for each window, zeros after its last one, and then the
    /// [`over_sums`](Self::over_sums).
    weights: Vec<f32>,
    /// The most source pixels a window reads: 1 to [`MAX_WEIGHTS`].
    longest: usize,
    /// `longest`, rounded up to a multiple of [`STEP`].
    room: usize,
}

impl Windows {
    fn new(width: u32, new_width: u32) -> Self {
        let ratio = width as f32 / new_width as f32;
        let sratio = ratio.max(1.0);
        let src_support = SUPPORT * sratio;
        let isratio = 1.0 / sratio;
        let each: Vec<_> = (0..new_width)
            .map(|outx| {
                let inx = (outx as f32 + 0.5) * ratio;
                let left = (inx - src_support).floor() as i32;
                let mut left = left.max(0).min(width as i32 - 1) as usize;
                let right = (inx + src_support).ceil() as i32;
                let mut right = right.max(left as i32 + 1).min(width as i32) as usize;
                while right - left > MAX_WEIGHTS {
                    right -= 1;
                    left += 1;
                }
                left..right
            })
            .collect();
        let longest = each.iter().map(Range::len).max().unwrap_or(1);
        let room = longest.next_multiple_of(STEP);
        let weighed = each.len() * room;
        let mut weights = vec![0.0; weighed + each.len().next_multiple_of(LANES)];
        let (by_window, over_sums) = weights.split_at_mut(weighed);
        let slots = by_window.chunks_exact_mut(room).zip(over_sums);
        for ((outx, window), (weights, over_sum)) in each.iter().enumerate().zip(slots) {
            let inx = (outx as f32 + 0.5) * ratio - 0.5;
            let mut sum = 0.0;
            for (weight, i) in weights.iter_mut().zip(window.clone()) {
                *weight = filter((i as f32 - inx) * isratio);
                sum += *weight;
            }
            *over_sum = 1.0 / sum;
        }
        Self {
            each,
            weights,
            longest,
            room,
        }
    }

    /// 1 over the sum of each window's weights, padded with zeros to a whole [`Block`].
    fn over_sums(&self) -> &[f32] {
        &self.weights[self.each.len() * self.room..]
    }

    /// The windows that read a pixel of `pixels`, searched from `near`, the result for the row
    /// before. Empty or backward when only trimmed windows lie there.
    fn reading(&self, pixels: Range<usize>, near: Range<usize>) -> Range<usize> {
        let (mut from, mut to) = (near.start, near.end);
        while from > 0 && self.each[from - 1].end > pixels.start {
            from -= 1;
        }
        while self.each.get(from).is_some_and(|w| w.end <= pixels.start) {
            from += 1;
        }
        while to > 0 && self.each[to - 1].start >= pixels.end {
            to -= 1;
        }
        while self.each.get(to).is_some_and(|w| w.start < pixels.end) {
            to += 1;
        }
        from..to
    }
}

struct Rows<'a> {
    across: &'a Windows,
    /// The source row being scaled, padded with clear pixels so that every window has `room` pixels
    /// to read.
    source: &'a mut [Source],
    /// The output pixels of the last row that may be painted.
    scaled: Range<usize>,
    sums: &'a mut [[f32; 4]],
    /// The rows kept. Source row `y` is at place `y % held`, with `blocks` blocks each.
    kept: &'a mut [Block],
    /// The blocks of each kept row that may be painted. The others hold stale values and are not
    /// read.
    drawn: [Range<usize>; MAX_WEIGHTS],
    held: usize,
    blocks: usize,
}

impl Rows<'_> {
    /// Scales the source row `y` across, into the place of the row `held` before it.
    fn scale(&mut self, y: usize, row: &[u8]) {
        let pixels = row.as_chunks::<4>().0;
        let place = y % self.held;
        self.drawn[place] = 0..0;
        let Some(painted) = painted(row) else {
            return;
        };
        self.scaled = self.across.reading(painted, self.scaled.clone());
        let (from, to) = (self.scaled.start, self.scaled.end);
        if from >= to {
            return;
        }
        let (windows, room) = (&self.across.each, self.across.room);
        // Pixels past the row's end are clear and are not read.
        let read = windows[from].start..(windows[to - 1].start + room).min(pixels.len());
        for (source, pixel) in self.source[read.clone()].iter_mut().zip(&pixels[read]) {
            let [red, green, blue, alpha] = pixel.map(|byte| f32::from(byte) * BYTE_UNIT);
            *source = [[red, green, blue, alpha], [alpha, alpha, alpha, 1.0]];
        }
        let drawn = from / LANES..to.div_ceil(LANES);
        self.sums[drawn.start * LANES..from].fill([0.0; 4]);
        self.sums[to..drawn.end * LANES].fill([0.0; 4]);
        let weights = self.across.weights[from * room..].chunks_exact(room);
        for ((sum, window), weights) in self.sums[from..to]
            .iter_mut()
            .zip(&windows[from..to])
            .zip(weights)
        {
            *sum = weighted_sum(&self.source[window.start..window.start + room], weights);
        }
        let sums = self.sums.as_chunks().0[drawn.clone()].iter();
        let over_sums = &self.across.over_sums().as_chunks().0[drawn.clone()];
        let kept = &mut self.kept[place * self.blocks..][drawn.clone()];
        for ((block, sums), over_sums) in kept.iter_mut().zip(sums).zip(over_sums) {
            *block = scaled_across(sums, over_sums);
        }
        self.drawn[place] = drawn;
    }

    /// Sums the kept rows of `window` into `sums` and writes the output row to `out`, which must be
    /// clear.
    fn blend(
        &self,
        window: &Range<usize>,
        (weights, over_sum): (&[f32], &f32),
        sums: &mut [Block],
        out: &mut [u8],
    ) {
        let drawn = |y: usize| self.drawn[y % self.held].clone();
        let mut all = self.blocks..0;
        for drawn in window.clone().map(drawn).filter(|drawn| !drawn.is_empty()) {
            all = all.start.min(drawn.start)..all.end.max(drawn.end);
        }
        if all.is_empty() {
            return;
        }
        sums[all.clone()].fill([[0.0; LANES]; 4]);
        for (y, &weight) in window.clone().zip(weights) {
            let row = &self.kept[y % self.held * self.blocks..];
            add_weighted(&mut sums[drawn(y)], &row[drawn(y)], weight);
        }
        let bytes = |sums: &Block| to_bytes(sums, *over_sum);
        let (whole, rest) = out[all.start * LANES * 4..].as_chunks_mut::<{ LANES * 4 }>();
        for (pixels, sums) in whole.iter_mut().zip(&sums[all.clone()]) {
            pixels.copy_from_slice(bytes(sums).as_flattened());
        }
        // The last block may end past the row.
        if let Some(sums) = sums[all].get(whole.len()) {
            rest.copy_from_slice(&bytes(sums).as_flattened()[..rest.len()]);
        }
    }
}

/// The part of `row` that holds all its painted pixels, in steps of four, or `None` when every
/// pixel is clear.
fn painted(row: &[u8]) -> Option<Range<usize>> {
    const ALPHAS: [u8; 16] = [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];
    let paints = |four: &[u8; 16]| u128::from_ne_bytes(*four) & u128::from_ne_bytes(ALPHAS) != 0;
    let (fours, rest) = row.as_chunks::<16>();
    let first = fours.iter().position(paints);
    let last = fours.iter().rposition(paints);
    let start = first.unwrap_or(fours.len()) * 4;
    let end = if rest.iter().skip(3).step_by(4).any(|&alpha| alpha != 0) {
        row.len() / 4
    } else {
        last? * 4 + 4
    };
    Some(start..end)
}

/// The weighted sum of `pixels`. There are as many pixels as weights, a multiple of [`STEP`].
#[inline(always)]
fn weighted_sum(pixels: &[Source], weights: &[f32]) -> [f32; 4] {
    let steps = pixels.as_chunks::<STEP>().0.iter();
    let mut sum = [0.0; 4];
    for (pixels, weights) in steps.zip(weights.as_chunks::<STEP>().0) {
        for k in 0..STEP {
            let [color, alpha] = &pixels[k];
            for c in 0..4 {
                sum[c] += color[c] * weights[k] * alpha[c];
            }
        }
    }
    sum
}

/// Adds colour times `weight` times alpha, and alpha times `weight`.
fn add_weighted(sums: &mut [Block], row: &[Block], weight: f32) {
    for (sum, row) in sums.iter_mut().zip(row) {
        let color = |c: usize| -> [f32; LANES] {
            std::array::from_fn(|i| sum[c][i] + row[c][i] * weight * row[3][i])
        };
        let alpha = std::array::from_fn(|i| sum[3][i] + row[3][i] * weight);
        *sum = [color(0), color(1), color(2), alpha];
    }
}

/// 1 over each sum of alphas, and 0 for a clear pixel.
#[inline(always)]
fn over_alphas(alphas: &[f32; LANES]) -> [f32; LANES] {
    alphas.map(|alpha| if alpha != 0.0 { 1.0 / alpha } else { 0.0 })
}

/// The first pass's pixels: colour over the sum of the alphas, alpha over the sum of the weights,
/// both truncated to a byte and divided by 255 again. A value past 1 saturates.
#[inline(always)]
fn scaled_across(sums: &[[f32; 4]; LANES], over_sums: &[f32; LANES]) -> Block {
    let plane = |c: usize| [sums[0][c], sums[1][c], sums[2][c], sums[3][c]];
    let over = over_alphas(&plane(3));
    let unit = |bytes: [u8; LANES]| bytes.map(|byte| f32::from(byte) * BYTE_UNIT);
    [
        unit(truncated(&plane(0), &over)),
        unit(truncated(&plane(1), &over)),
        unit(truncated(&plane(2), &over)),
        unit(truncated(&plane(3), over_sums)),
    ]
}

/// The second pass's pixels, computed as in [`scaled_across`], as bytes.
#[inline(always)]
fn to_bytes(sums: &Block, over_sum: f32) -> [[u8; 4]; LANES] {
    let over = over_alphas(&sums[3]);
    let red = truncated(&sums[0], &over);
    let green = truncated(&sums[1], &over);
    let blue = truncated(&sums[2], &over);
    let alpha = truncated(&sums[3], &[over_sum; LANES]);
    std::array::from_fn(|i| [red[i], green[i], blue[i], alpha[i]])
}

#[inline(always)]
fn truncated(sums: &[f32; LANES], over: &[f32; LANES]) -> [u8; LANES] {
    std::array::from_fn(|i| (sums[i] * over[i] * 255.0) as u8)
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

#[cfg(test)]
mod tests;
