//! The reference of the glass pass's blur: the dual Kawase blur of the level plan
//! (`src/glass/levels.rs`), pass by pass as the GPU runs it, on the CPU in `f32`.
//!
//! How each step matches the GPU:
//!
//! - **Sampling.** Each tap is a bilinear read at a position in source texels, computed from the
//!   output pixel's centre as the shaders compute it from the fragment position, and clamped
//!   half a texel inside the source level: the texels the region holds, as a clamp-to-edge
//!   sampler reads them. The tap positions are whole half texels from the mapped centre, so the
//!   weights are multiples of 1/4 on each axis, exact in the GPU's fixed-point filter.
//! - **Colour.** The texels are decoded from 8-bit sRGB to linear before they are filtered, as
//!   an `RGBA8Unorm_sRGB` texture's sampler decodes them; alpha is linear. The weighted sum and
//!   the divide are `f32`.
//! - **Each level is rounded** ([`Rounding::EachLevel`]): every pass writes its level as an
//!   `RGBA8Unorm_sRGB` target stores it (the colour encoded to the nearest 8-bit sRGB value,
//!   alpha to the nearest 8-bit value) and the next pass reads those bytes back. A GPU may round
//!   a value at a midpoint the other way, and its filter and its decode may keep fewer bits than
//!   `f32`: not modelled. [`Rounding::Never`] keeps every level in `f32`, for the tests that
//!   measure the plan's response.
#![cfg(test)]

#[path = "../../../glass/mod.rs"]
pub(crate) mod plan;

use self::plan::{LevelPlan, Pass, level_size};
use super::Image;
use super::blend::{encode_pixel, srgb};
use crate::geometry::Size;

/// Whether each level is rounded to what its 8-bit target stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rounding {
    /// Each pass's output is encoded to 8 bits a channel and decoded back, as the GPU's
    /// `RGBA8Unorm_sRGB` targets hold it: the blur the GPU runs.
    EachLevel,
    /// Every level stays in `f32`: the plan's own response, with nothing lost to rounding.
    Never,
}

/// One level of the blur: linear, premultiplied texels, row by row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Texels {
    pub(crate) width: u32,
    pub(crate) height: u32,
    texels: Vec<[f32; 4]>,
}

/// The linear value of an 8-bit sRGB pixel: the colour through the sRGB table, alpha as it is.
fn decode(bytes: &[u8; 4]) -> [f32; 4] {
    let table = srgb();
    [
        table.decode(bytes[0]),
        table.decode(bytes[1]),
        table.decode(bytes[2]),
        f32::from(bytes[3]) / 255.0,
    ]
}

impl Texels {
    /// A level of `width` by `height` texels of zero.
    pub(crate) fn zeroed(width: u32, height: u32) -> Texels {
        Texels {
            width,
            height,
            texels: vec![[0.0; 4]; width as usize * height as usize],
        }
    }

    /// `image`'s pixels decoded to linear.
    pub(crate) fn decoded(image: &Image) -> Texels {
        Texels {
            width: image.width,
            height: image.height,
            texels: image.pixels.as_chunks::<4>().0.iter().map(decode).collect(),
        }
    }

    /// The texels as an `RGBA8Unorm_sRGB` target stores them.
    pub(crate) fn encoded(&self) -> Image {
        Image {
            width: self.width,
            height: self.height,
            pixels: self.texels.iter().flat_map(|&t| encode_pixel(t)).collect(),
        }
    }

    fn index(&self, x: u32, y: u32) -> usize {
        y as usize * self.width as usize + x as usize
    }

    /// The texel at `(x, y)`.
    pub(crate) fn texel(&self, x: u32, y: u32) -> [f32; 4] {
        self.texels[self.index(x, y)]
    }

    /// Sets the texel at `(x, y)`.
    pub(crate) fn set(&mut self, x: u32, y: u32, value: [f32; 4]) {
        let i = self.index(x, y);
        self.texels[i] = value;
    }

    fn size(&self) -> Size {
        Size {
            w: self.width,
            h: self.height,
        }
    }

    /// Every texel as its 8-bit target stores it and the next pass reads it back.
    fn round_to_target(&mut self) {
        for texel in &mut self.texels {
            *texel = decode(&encode_pixel(*texel));
        }
    }

    /// The bilinear read at `(x, y)` in texels, the position clamped half a texel inside the
    /// level, so only the level's own texels are read.
    fn bilinear(&self, x: f32, y: f32) -> [f32; 4] {
        let axis = |at: f32, side: u32| {
            let at = at.clamp(0.5, side as f32 - 0.5) - 0.5;
            let low = at.floor();
            let first = low as u32;
            (first, (first + 1).min(side - 1), at - low)
        };
        let (x0, x1, fx) = axis(x, self.width);
        let (y0, y1, fy) = axis(y, self.height);
        let row = |y: u32| {
            let (a, b) = (self.texel(x0, y), self.texel(x1, y));
            [0, 1, 2, 3].map(|c| a[c] + (b[c] - a[c]) * fx)
        };
        let (top, bottom) = (row(y0), row(y1));
        [0, 1, 2, 3].map(|c| top[c] + (bottom[c] - top[c]) * fy)
    }
}

/// One pass of `pass` over `source` into a level of `size`: each output texel the weighted sum
/// of the pass's taps around its centre mapped into the source, `offset` texels apart, divided
/// by the weights' sum.
fn run_pass(pass: Pass, source: &Texels, size: Size, offset: f32) -> Texels {
    let mut out = Texels::zeroed(size.w, size.h);
    for y in 0..size.h {
        let cy = pass.source_centre(y as f32 + 0.5);
        for x in 0..size.w {
            let cx = pass.source_centre(x as f32 + 0.5);
            let mut sum = [0.0f32; 4];
            for tap in pass.taps() {
                let sample = source.bilinear(
                    cx + f32::from(tap.x) * offset,
                    cy + f32::from(tap.y) * offset,
                );
                let weight = f32::from(tap.weight);
                for c in 0..4 {
                    sum[c] += weight * sample[c];
                }
            }
            out.set(x, y, sum.map(|v| v / pass.weight_sum()));
        }
    }
    out
}

/// `source` (the half-size level) blurred by `plan`, each level rounded as `rounding` says.
pub(crate) fn blur_texels(source: Texels, plan: LevelPlan, rounding: Rounding) -> Texels {
    let half = source.size();
    let offset = plan.offset_texels();
    let mut level = source;
    for (pass, from) in plan.passes() {
        let to = match pass {
            Pass::Down => from + 1,
            Pass::Up => from - 1,
        };
        level = run_pass(pass, &level, level_size(half, to), offset);
        if rounding == Rounding::EachLevel {
            level.round_to_target();
        }
    }
    level
}

/// The first level below `src` (the half-size backdrop as its 8-bit target holds it) after the
/// first down pass of `plan`, as its `RGBA8Unorm_sRGB` target stores it. Only the Metal blur's
/// test reads it.
#[cfg(target_vendor = "apple")]
pub(crate) fn first_level(src: &Image, plan: LevelPlan) -> Image {
    let source = Texels::decoded(src);
    let size = level_size(source.size(), 1);
    let mut level = run_pass(Pass::Down, &source, size, plan.offset_texels());
    level.round_to_target();
    level.encoded()
}

/// What a half-size texel holds of `surface` (a level at surface size): the mean of the surface
/// texels it covers, two by two (one or two at an odd edge). It models where a half-size texel
/// reads, its footprint, and not how the backdrop pass draws it, for the reach's tests.
pub(crate) fn half_size_read(surface: &Texels) -> Texels {
    let half = level_size(surface.size(), 1);
    let mut out = Texels::zeroed(half.w, half.h);
    for y in 0..half.h {
        for x in 0..half.w {
            let covered = [(0, 0), (1, 0), (0, 1), (1, 1)]
                .map(|(dx, dy)| (2 * x + dx, 2 * y + dy))
                .into_iter()
                .filter(|&(sx, sy)| sx < surface.width && sy < surface.height);
            let (mut sum, mut count) = ([0.0f32; 4], 0.0f32);
            for (sx, sy) in covered {
                let texel = surface.texel(sx, sy);
                sum = [0, 1, 2, 3].map(|c| sum[c] + texel[c]);
                count += 1.0;
            }
            out.set(x, y, sum.map(|v| v / count));
        }
    }
    out
}

/// The composite's read of `half` (a half-size level) at each pixel of a surface of `surface`:
/// the bilinear read at the surface pixel's centre mapped to half size, clamped to the level.
pub(crate) fn composite_read(half: &Texels, surface: Size) -> Texels {
    let mut out = Texels::zeroed(surface.w, surface.h);
    for y in 0..surface.h {
        for x in 0..surface.w {
            let at = |p: u32| (p as f32 + 0.5) * 0.5;
            out.set(x, y, half.bilinear(at(x), at(y)));
        }
    }
    out
}

/// `src`, the half-size backdrop as its 8-bit sRGB target holds it, blurred by `plan` with each
/// level rounded as the GPU's targets store it ([`Rounding::EachLevel`]). A plan of one level
/// returns the image as it is.
pub(crate) fn blur(src: &Image, plan: LevelPlan) -> Image {
    blur_texels(Texels::decoded(src), plan, Rounding::EachLevel).encoded()
}

mod tests;
