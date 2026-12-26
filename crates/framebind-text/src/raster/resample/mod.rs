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
//! pixels it had: the Mitchell filter (B = C = 1/3, its weights taken as absolute values), across
//! then down, the values between the two as bytes over 255, each channel truncated to a byte. Colour
//! is weighted by alpha, so the transparent edge of an image does not darken its colours.
//!
//! The rows go through both passes one after another: a source row is scaled across when the
//! first output row reads it, and kept, as floats, only while an output row still does. Clear
//! pixels add nothing to any sum, so both passes leave out the clear ends of each row. Every sum is
//! made in swash's order of `f32` operations, so the bytes are swash's.

use std::ops::Range;

use super::png::{Stage, stage};
use crate::atlas::wipe;
use crate::raster::wiped::WipedBytes;

/// The filter reaches this many source pixels on each side, at a scale of 1 or more.
const SUPPORT: f32 = 2.0;

/// The most source pixels one output pixel reads in a pass; swash trims a wider window evenly
/// from both ends.
const MAX_WEIGHTS: usize = 64;

/// What a pixel a pass writes costs, in the units of [`crate::raster::work`].
const WRITTEN_PX_WORK: u64 = 2;

/// What each source pixel read for it costs.
const READ_PX_WORK: u64 = 1;

/// A byte value times this is its share of 255, as swash works it out.
const BYTE_UNIT: f32 = 1.0 / 255.0;

/// The pixels in a [`Block`].
const LANES: usize = 4;

/// The pixels one step of [`weighted_sum`] adds; every window has a multiple of it.
const STEP: usize = 4;

/// Pixels side by side, a channel after the other (red, green, blue, alpha): what one step of the
/// loops over a row works on, so that a compiler sees one operation for all of them.
type Block = [[f32; LANES]; 4];

/// A source pixel, each channel over 255, and what each is weighted by: the pixel's alpha three
/// times, and 1.
type Source = [[f32; 4]; 2];

/// `image`, `w` by `h` pixels of straight RGBA, scaled to `to_w` by `to_h` (each at least 1),
/// as straight RGBA. The rows between the two passes are wiped when they are dropped, as the
/// result is.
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

/// What [`mitchell`] costs for these sizes, in the units of [`crate::raster::work`]: each pixel a
/// pass writes, and each source pixel it reads for it.
pub(super) fn mitchell_work(w: u32, h: u32, to_w: u32, to_h: u32) -> u64 {
    let pass = |from: u32, to: u32, lines: u32| {
        let reach = (2.0 * SUPPORT * (from as f32 / to as f32).max(1.0)).ceil() as u64;
        let read = (reach + 1).min(MAX_WEIGHTS as u64).min(u64::from(from));
        u64::from(to) * u64::from(lines) * (WRITTEN_PX_WORK + read * READ_PX_WORK)
    };
    pass(w, to_w, h) + pass(h, to_h, to_w)
}

/// Floats made of pixels, zeroed ([`wipe`]) when dropped.
struct Floats(Vec<f32>);

impl Drop for Floats {
    fn drop(&mut self) {
        stage(Stage::Wipe, || wipe(&mut self.0));
    }
}

/// The source pixels each output pixel of a pass reads, and their weights. Both ends of a window
/// are at or past those of the one before.
struct Windows {
    each: Vec<Range<usize>>,
    /// The windows' weights, `room` for each, with zeros after a window's last, and behind them
    /// [`over_sums`](Self::over_sums): one list for both.
    weights: Vec<f32>,
    /// The most source pixels a window reads: 1 to [`MAX_WEIGHTS`].
    longest: usize,
    /// `longest`, up to a multiple of [`STEP`].
    room: usize,
}

impl Windows {
    /// The windows that take `width` pixels to `new_width`, as swash's `sample_dir` has them.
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

    /// 1 over the sum of each window's weights; zeros after the last, up to a whole [`Block`].
    fn over_sums(&self) -> &[f32] {
        &self.weights[self.each.len() * self.room..]
    }

    /// The windows that read a pixel of `pixels`, looked for from `near` on: those of the row
    /// before, whose painted part is seldom far from this one's. None (an empty or a backward
    /// range) for pixels that windows cut to [`MAX_WEIGHTS`] leave out.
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

/// The source rows scaled across, as many as an output row reads.
struct Rows<'a> {
    across: &'a Windows,
    /// The source row being scaled, and clear pixels after it, so that every window has `room`
    /// pixels to read.
    source: &'a mut [Source],
    /// The pixels of the last row scaled that may be painted.
    scaled: Range<usize>,
    /// The sums of the row being scaled.
    sums: &'a mut [[f32; 4]],
    /// The rows kept, source row `y` at place `y % held`, each of `blocks` blocks.
    kept: &'a mut [Block],
    /// Of each row kept, the blocks that may not be clear; what `kept` holds of the others is not
    /// read.
    drawn: [Range<usize>; MAX_WEIGHTS],
    held: usize,
    blocks: usize,
}

impl Rows<'_> {
    /// Scales the source row `y`, the bytes `row`, across, in the place of the row `held` before.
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
        // What those windows read; of the pixels past the row's end, which are clear, nothing.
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

    /// The output row of `window`: the rows it reads, all of them kept, summed under `weights` in
    /// `sums` (a row of blocks) and written to `out`, which is clear.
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
        // The last block, where the row ends in it.
        if let Some(sums) = sums[all].get(whole.len()) {
            rest.copy_from_slice(&bytes(sums).as_flattened()[..rest.len()]);
        }
    }
}

/// The part of `row` that holds all its painted pixels, in whole steps of four; `None` when every
/// pixel is clear.
fn painted(row: &[u8]) -> Option<Range<usize>> {
    /// The alphas of four pixels.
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

/// The sum of `pixels`, each channel times its pixel's weight and then what it is weighted by; as
/// many pixels as weights, a multiple of [`STEP`].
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

/// Adds the pixels `row` to `sums`: colour times `weight` times alpha, and alpha times `weight`.
fn add_weighted(sums: &mut [Block], row: &[Block], weight: f32) {
    for (sum, row) in sums.iter_mut().zip(row) {
        let color = |c: usize| -> [f32; LANES] {
            std::array::from_fn(|i| sum[c][i] + row[c][i] * weight * row[3][i])
        };
        let alpha = std::array::from_fn(|i| sum[3][i] + row[3][i] * weight);
        *sum = [color(0), color(1), color(2), alpha];
    }
}

/// 1 over each sum of alphas; 0 for a clear pixel, whose sums are all 0.
#[inline(always)]
fn over_alphas(alphas: &[f32; LANES]) -> [f32; LANES] {
    alphas.map(|alpha| if alpha != 0.0 { 1.0 / alpha } else { 0.0 })
}

/// The pixels of `sums`, of the first pass: colour over the sum of the alphas, and that over the
/// sum of the weights (`over_sums` has 1 over each), truncated to a byte (a value past 1
/// saturates) and over 255 again.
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

/// The pixels of `sums`, of the second pass, as [`scaled_across`] makes them, in bytes.
#[inline(always)]
fn to_bytes(sums: &Block, over_sum: f32) -> [[u8; 4]; LANES] {
    let over = over_alphas(&sums[3]);
    let red = truncated(&sums[0], &over);
    let green = truncated(&sums[1], &over);
    let blue = truncated(&sums[2], &over);
    let alpha = truncated(&sums[3], &[over_sum; LANES]);
    std::array::from_fn(|i| [red[i], green[i], blue[i], alpha[i]])
}

/// Each of `sums` times `over`, as a byte.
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
