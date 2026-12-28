//! The reference of the glass pass. Here, its dual Kawase blur (`src/glass/levels.rs`), pass by
//! pass as the GPU runs it. `pass.rs` runs the whole pass, and `composite.rs` is the glass shader.
//!
//! - A tap is a bilinear read held half a texel inside the source region. The taps lie whole texels
//!   from the mapped centre, so their weights are multiples of 1/4 and exact on a GPU too.
//! - The texels are sRGB-encoded and filtered as they are. In linear light, light text on a dark
//!   page would glow through the glass.
//! - Each pass rounds its level to 8 bits, as an `RGBA8Unorm` target does. A GPU may round a
//!   midpoint the other way.

use super::Image;
use crate::clip::PixelRect;
#[cfg(test)]
use crate::geometry::Size;
use crate::glass::Pass;
#[cfg(test)]
use crate::glass::{level_size, rung_level};

mod composite;
pub(crate) mod pass;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rounding {
    EachLevel,
    /// Every level stays in `f32`, to measure a rung's own response.
    #[cfg(test)]
    Never,
}

/// One level of the blur: premultiplied, sRGB-encoded texels, 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Texels {
    pub(crate) width: u32,
    pub(crate) height: u32,
    texels: Vec<[f32; 4]>,
}

fn read(bytes: &[u8; 4]) -> [f32; 4] {
    bytes.map(|b| f32::from(b) / 255.0)
}

/// The bytes an `RGBA8Unorm` target stores of `value`.
fn store(value: [f32; 4]) -> [u8; 4] {
    value.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn rounded(value: [f32; 4]) -> [f32; 4] {
    read(&store(value))
}

impl Texels {
    pub(crate) fn zeroed(width: u32, height: u32) -> Texels {
        Texels {
            width,
            height,
            texels: vec![[0.0; 4]; width as usize * height as usize],
        }
    }

    pub(crate) fn of_image(image: &Image) -> Texels {
        Texels {
            width: image.width,
            height: image.height,
            texels: image.pixels.as_chunks::<4>().0.iter().map(read).collect(),
        }
    }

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

    pub(crate) fn texel(&self, x: u32, y: u32) -> [f32; 4] {
        self.texels[self.index(x, y)]
    }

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

    #[cfg(test)]
    fn area(&self) -> PixelRect {
        PixelRect {
            x: 0,
            y: 0,
            w: self.width,
            h: self.height,
        }
    }

    /// The bilinear read at `(x, y)` in texels, clamped to the edge.
    pub(super) fn bilinear(&self, x: f32, y: f32) -> [f32; 4] {
        self.filtered(x, y, |fraction| fraction)
    }

    /// [`Texels::bilinear`] with the fraction between two texels rounded to 1/256, as a GPU's
    /// sampler does. The lens reads at any fraction, where exact weights would be up to 6 levels
    /// off at a hard edge.
    pub(crate) fn sampled(&self, x: f32, y: f32) -> [f32; 4] {
        self.filtered(x, y, |fraction| (fraction * 256.0).round() / 256.0)
    }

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

/// Runs `pass` over the region `from` of `source` into the region `to` of `out`. Each tap is held
/// half a texel inside `from`, and texels of `out` outside `to` stay.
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

/// [`run_pass`] over the whole of `source`.
#[cfg(test)]
fn run_whole_pass(pass: Pass, source: &Texels, size: Size, rounding: Rounding) -> Texels {
    let mut out = Texels::zeroed(size.w, size.h);
    let regions = (source.area(), out.area());
    run_pass(pass, (source, &mut out), regions, rounding);
    out
}

/// Rung `rung` of the blur over `half`: down to level `rung`, then one pass up.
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

/// The first level below `src`, for the Metal blur's test.
#[cfg(all(test, target_vendor = "apple"))]
pub(crate) fn first_level(src: &Image) -> Image {
    let source = Texels::of_image(src);
    let size = level_size(source.size(), 1);
    run_whole_pass(Pass::Down, &source, size, Rounding::EachLevel).to_image()
}

/// Each half-size texel is the mean of the surface texels it covers.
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

/// The composite's read of `level`, the size of level `n`, at each pixel of a surface.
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

/// Rung `rung` over `src`, with each level rounded.
#[cfg(test)]
pub(crate) fn blur(src: &Image, rung: u8) -> Image {
    rung_of(&Texels::of_image(src), rung, Rounding::EachLevel).to_image()
}

#[cfg(test)]
mod tests;
