//! The reference of the glass pass. Here, its blur: the dual Kawase blur of the ladder
//! (`src/glass/levels.rs`), pass by pass as the GPU runs it, on the CPU in `f32`. `pass.rs` runs the
//! whole pass, and `composite.rs` is the glass shader.
//!
//! How each step of the blur matches the GPU:
//!
//! - **Sampling.** Each tap is a bilinear read at a position in source texels, computed from the
//!   output pixel's centre as the shaders compute it from the fragment position, and clamped
//!   half a texel inside the source level: the texels the region holds, as a clamp-to-edge
//!   sampler reads them. The tap positions are whole texels from the mapped centre, so the
//!   weights are multiples of 1/4 on each axis, exact in the GPU's fixed-point filter.
//! - **Colour.** The texels are the sRGB-encoded values the target holds, filtered as they are, as
//!   an `RGBA8Unorm` texture's sampler reads them: Apple's glass blurs encoded values, and the
//!   model was fitted so. Blurred in linear light, light text on a dark page glows through the glass
//!   (15 to 20 levels too bright). The weighted sum and the divide are `f32`.
//! - **Each level is rounded** ([`Rounding::EachLevel`]): every pass writes its level as an
//!   `RGBA8Unorm` target stores it (each channel to the nearest 8-bit value) and the next pass
//!   reads those bytes back. A GPU may round a value at a midpoint the other way, and its filter
//!   may keep fewer bits than `f32`: not modelled. [`Rounding::Never`] keeps every level in `f32`, for
//!   the tests that measure a rung's response.

use super::Image;
use crate::clip::PixelRect;
#[cfg(test)]
use crate::geometry::Size;
use crate::glass::Pass;
#[cfg(test)]
use crate::glass::{level_size, rung_level};

mod composite;
pub(crate) mod pass;

/// Whether each level is rounded to what its 8-bit target stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rounding {
    /// Each pass's output is rounded to 8 bits a channel, as the GPU's `RGBA8Unorm` targets hold
    /// it: the blur the GPU runs.
    EachLevel,
    /// Every level stays in `f32`: the rung's own response, with nothing lost to rounding.
    #[cfg(test)]
    Never,
}

/// One level of the blur: premultiplied texels, their colour sRGB-encoded, 0 to 1, row by row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Texels {
    pub(crate) width: u32,
    pub(crate) height: u32,
    texels: Vec<[f32; 4]>,
}

/// What an `RGBA8Unorm` texture's sampler reads of a pixel's bytes.
fn read(bytes: &[u8; 4]) -> [f32; 4] {
    bytes.map(|b| f32::from(b) / 255.0)
}

/// The bytes an `RGBA8Unorm` target stores of `value`: each channel held to 0..=1 and rounded to
/// the nearest.
fn store(value: [f32; 4]) -> [u8; 4] {
    value.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// `value` as a target stores it and the next pass reads it back.
fn rounded(value: [f32; 4]) -> [f32; 4] {
    read(&store(value))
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

    /// `image`'s pixels as a blur pass reads them: their encoded values.
    pub(crate) fn of_image(image: &Image) -> Texels {
        Texels {
            width: image.width,
            height: image.height,
            texels: image.pixels.as_chunks::<4>().0.iter().map(read).collect(),
        }
    }

    /// The texels as an `RGBA8Unorm` target stores them.
    #[cfg(test)]
    pub(crate) fn to_image(&self) -> Image {
        Image {
            width: self.width,
            height: self.height,
            pixels: self.texels.iter().flat_map(|&t| store(t)).collect(),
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

    #[cfg(test)]
    fn size(&self) -> Size {
        Size {
            w: self.width,
            h: self.height,
        }
    }

    /// Its whole area, as a region of itself.
    #[cfg(test)]
    fn area(&self) -> PixelRect {
        PixelRect {
            x: 0,
            y: 0,
            w: self.width,
            h: self.height,
        }
    }

    /// The bilinear read at `(x, y)` in texels, the position clamped half a texel inside the
    /// level, so only the level's own texels are read.
    pub(super) fn bilinear(&self, x: f32, y: f32) -> [f32; 4] {
        self.filtered(x, y, |fraction| fraction)
    }

    /// [`Texels::bilinear`] as the GPU's sampler weighs it: the fraction between two texels rounded
    /// to a step of 1/256. At a high-contrast edge read at any fraction, as the lens reads, the
    /// exact weights differ from the GPU's by up to 6 levels near black; these match it.
    pub(crate) fn sampled(&self, x: f32, y: f32) -> [f32; 4] {
        self.filtered(x, y, |fraction| (fraction * 256.0).round() / 256.0)
    }

    /// The bilinear read at `(x, y)` with the fraction between texels on each axis as `weight`
    /// gives it.
    fn filtered(&self, x: f32, y: f32, weight: impl Fn(f32) -> f32) -> [f32; 4] {
        let axis = |at: f32, side: u32| {
            let at = at.clamp(0.5, side as f32 - 0.5) - 0.5;
            let low = at.floor();
            let first = low as u32;
            (first, (first + 1).min(side - 1), weight(at - low))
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

/// One pass of `pass` over the region `from` of `source` into the region `to` of `out`: each output
/// texel the weighted sum of the pass's taps around its centre mapped into the source, each tap
/// clamped half a texel inside `from`, divided by the weights' sum and rounded as `rounding` says. The texels of `out` outside `to` stay.
fn run_pass(
    pass: Pass,
    (source, out): (&Texels, &mut Texels),
    (from, to): (PixelRect, PixelRect),
    rounding: Rounding,
) {
    let inside =
        |at: f32, start: u32, side: u32| at.clamp(start as f32 + 0.5, (start + side) as f32 - 0.5);
    for y in to.rows() {
        let cy = pass.source_centre(y as f32 + 0.5);
        for x in to.columns() {
            let cx = pass.source_centre(x as f32 + 0.5);
            let mut sum = [0.0f32; 4];
            for tap in pass.taps() {
                let sample = source.bilinear(
                    inside(cx + f32::from(tap.x), from.x, from.w),
                    inside(cy + f32::from(tap.y), from.y, from.h),
                );
                let weight = f32::from(tap.weight);
                for c in 0..4 {
                    sum[c] += weight * sample[c];
                }
            }
            let value = sum.map(|v| v / pass.weight_sum());
            out.set(
                x,
                y,
                match rounding {
                    Rounding::EachLevel => rounded(value),
                    #[cfg(test)]
                    Rounding::Never => value,
                },
            );
        }
    }
}

/// [`run_pass`] over the whole of `source` into a level of `size`.
#[cfg(test)]
fn run_whole_pass(pass: Pass, source: &Texels, size: Size, rounding: Rounding) -> Texels {
    let mut out = Texels::zeroed(size.w, size.h);
    let regions = (source.area(), out.area());
    run_pass(pass, (source, &mut out), regions, rounding);
    out
}

/// Rung `rung` of the blur ladder over `half` (the half-size level), each level rounded as `rounding`
/// says: down to level `rung` and one pass up from it. Rung 0 is `half`.
#[cfg(test)]
pub(crate) fn rung_of(half: &Texels, rung: u8, rounding: Rounding) -> Texels {
    let mut level = half.clone();
    for to in 1..=rung {
        level = run_whole_pass(Pass::Down, &level, level_size(half.size(), to), rounding);
    }
    if rung == 0 {
        return level;
    }
    let size = level_size(half.size(), rung_level(rung));
    run_whole_pass(Pass::Up, &level, size, rounding)
}

/// The first level below `src` (the half-size backdrop as its 8-bit target holds it), as its
/// `RGBA8Unorm` target stores it. Only the Metal blur's test reads it.
#[cfg(all(test, target_vendor = "apple"))]
pub(crate) fn first_level(src: &Image) -> Image {
    let source = Texels::of_image(src);
    let size = level_size(source.size(), 1);
    run_whole_pass(Pass::Down, &source, size, Rounding::EachLevel).to_image()
}

/// What a half-size texel holds of `surface` (a level at surface size): the mean of the surface
/// texels it covers, two by two (one or two at an odd edge), as the shrink pass reads a page.
#[cfg(test)]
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

/// The composite's read of `level` (a rung of the size of level `n`) at each pixel of a surface of
/// `surface`: the bilinear read at the surface pixel's centre mapped to that size, clamped to the
/// level.
#[cfg(test)]
pub(crate) fn composite_read(level: &Texels, n: u8, surface: Size) -> Texels {
    let scale = 1.0 / f32::from(1u16 << n);
    let mut out = Texels::zeroed(surface.w, surface.h);
    for y in 0..surface.h {
        for x in 0..surface.w {
            let at = |p: u32| (p as f32 + 0.5) * 0.5 * scale;
            out.set(x, y, level.bilinear(at(x), at(y)));
        }
    }
    out
}

/// Rung `rung` over `src`, the half-size backdrop as its 8-bit target holds it, with each level rounded
/// as the GPU's targets store it ([`Rounding::EachLevel`]).
#[cfg(test)]
pub(crate) fn blur(src: &Image, rung: u8) -> Image {
    rung_of(&Texels::of_image(src), rung, Rounding::EachLevel).to_image()
}

#[cfg(test)]
mod tests;
