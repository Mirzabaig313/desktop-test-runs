//! The CPU replica of `shaders/glass.wgsl`. Each function copies the shader's of the same name step
//! for step, and `tests/composite.rs` fails when the shader's text changes.
//!
//! A GPU's `pow` and `exp` may differ in the last bits. The backdrop is read with the weights of a
//! GPU's sampler ([`Texels::sampled`]).

use super::Texels;
use crate::color::srgb_to_linear;
use crate::glass::rung_level;
use crate::instances::GlassInstance;
use crate::testing::reference::shaders::{corner_radius, outside_clip, rounded_rect_distance};

/// The flat outputs of glass.wgsl's `vs_main`.
pub(crate) struct GlassVarying {
    centre: [f32; 2],
    half_size: [f32; 2],
    radii: [f32; 4],
    tone: [f32; 4],
    border: [f32; 4],
    clip: [f32; 4],
    lens_rim: [f32; 4],
    rim_c: [f32; 4],
    rim_mix: [f32; 4],
    sharp_inside: [f32; 4],
    blurred_inside: [f32; 4],
    offset: [f32; 2],
    reads: [f32; 3],
    border_width: f32,
    color_factor: f32,
    opacity: f32,
}

/// The target's size is left out, since [`Texels`] is read in texels.
pub(crate) fn glass_vs_main(glass: &GlassInstance) -> GlassVarying {
    let [x, y, w, h] = glass.bounds;
    let half_size = [w * 0.5, h * 0.5];
    let origin = [
        (glass.backdrop_origin & 0xFFFF) as f32,
        (glass.backdrop_origin >> 16) as f32,
    ];
    let place = glass.backdrop;
    GlassVarying {
        centre: [x + half_size[0], y + half_size[1]],
        half_size,
        radii: glass.radii,
        tone: glass.tone,
        border: glass.border,
        clip: glass.clip,
        lens_rim: glass.lens_rim,
        rim_c: glass.rim_c,
        rim_mix: glass.rim_mix,
        sharp_inside: inside_place(glass.sharp_read, place),
        blurred_inside: inside_place(glass.blurred_read, place),
        offset: [place[0] - origin[0], place[1] - origin[1]],
        reads: [glass.sharp_read, glass.blurred_read, glass.blurred_bend],
        border_width: glass.border_width,
        color_factor: glass.color_factor,
        opacity: glass.opacity,
    }
}

/// The weight of each channel in the luma.
const REC709: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// The outward unit normal of the rounded rectangle at `p`.
pub(crate) fn rounded_rect_normal(p: [f32; 2], half_size: [f32; 2], radius: f32) -> [f32; 2] {
    let r = radius.min(half_size[0].min(half_size[1]));
    let q = [p[0].abs() - half_size[0] + r, p[1].abs() - half_size[1] + r];
    let side = p.map(|v| if v >= 0.0 { 1.0 } else { -1.0 });
    if q[0] > 0.0 && q[1] > 0.0 {
        let length = (q[0] * q[0] + q[1] * q[1]).sqrt();
        return [side[0] * (q[0] / length), side[1] * (q[1] / length)];
    }
    if q[0] > q[1] {
        return [side[0], 0.0];
    }
    [0.0, side[1]]
}

/// How far in along the normal the backdrop is read, `depth` px from the edge of a surface whose
/// middle is `half` px in.
pub(crate) fn lens_bend(depth: f32, band: f32, curve: f32, half: f32) -> f32 {
    if depth >= curve {
        return 0.0;
    }
    let left = 1.0 - depth / curve;
    (band * left * left).min((half - depth).max(0.0))
}

/// The textures of a glass layer, sRGB-encoded.
#[derive(Clone)]
pub(crate) struct LayerRungs {
    /// The half-size target and the smaller levels.
    pub(crate) levels: Vec<Texels>,
    /// Rung 1. Empty when no surface of the layer reads it.
    pub(crate) light_blur: Texels,
}

impl LayerRungs {
    #[cfg(test)]
    pub(crate) fn of_level(level: Texels) -> LayerRungs {
        LayerRungs {
            levels: vec![level],
            light_blur: Texels::zeroed(0, 0),
        }
    }

    pub(crate) fn none() -> LayerRungs {
        LayerRungs {
            levels: Vec::new(),
            light_blur: Texels::zeroed(0, 0),
        }
    }
}

/// Where a read at `read` on the ladder may lie in the backdrop target.
fn inside_place(read: f32, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
    let texels = [read.floor(), read.ceil()].map(|rung| f32::from(1u8 << rung_level(rung as u8)));
    let axis = |place: f32, side: f32| {
        let [finer, smaller] = texels.map(|texel| (side / texel).ceil() * texel - 0.5 * texel);
        let start = place + 0.5 * texels[1];
        (start, start.max(place + finer.min(smaller)))
    };
    let ((x0, x1), (y0, y1)) = (axis(x, w), axis(y, h));
    [x0, y0, x1, y1]
}

/// `at` is in texels of the half-size target.
fn rung_at(rungs: &LayerRungs, rung: u8, at: [f32; 2]) -> [f32; 3] {
    let level = rung_level(rung);
    let scale = 1.0 / f32::from(1u8 << level);
    let texels = if rung == 1 {
        &rungs.light_blur
    } else {
        &rungs.levels[usize::from(level)]
    };
    let [r, g, b, _] = texels.sampled(at[0] * scale, at[1] * scale);
    [r, g, b]
}

/// The backdrop at the surface position `at`. The sampler's mix of two mip levels is a mix of two
/// rungs here.
fn backdrop_at(
    rungs: &LayerRungs,
    read: f32,
    at: [f32; 2],
    (inside, offset): ([f32; 4], [f32; 2]),
) -> [f32; 3] {
    let held =
        [0, 1].map(|axis| (at[axis] * 0.5 + offset[axis]).clamp(inside[axis], inside[axis + 2]));
    let rung = read.floor();
    let share = read - rung;
    let lower = rung_at(rungs, rung as u8, held);
    if share <= 0.0 {
        return lower;
    }
    blend(lower, rung_at(rungs, rung as u8 + 1, held), share)
}

/// WGSL's `mix`.
fn blend(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|c| a[c] * (1.0 - t) + b[c] * t)
}

/// The sharp read over the blurred one, by `mix[0]` where it is darker and `mix[1]` where it is
/// lighter.
pub(crate) fn mixed(sharp: [f32; 3], blurred: [f32; 3], mix: [f32; 2]) -> [f32; 3] {
    [0, 1, 2].map(|c| {
        let apart = sharp[c] - blurred[c];
        blurred[c] + mix[0] * apart.min(0.0) + mix[1] * apart.max(0.0)
    })
}

/// The tone curve on the luma of the encoded `color`.
pub(crate) fn toned(color: [f32; 3], tone: [f32; 4], factor: f32) -> [f32; 3] {
    let y = color[0] * REC709[0] + color[1] * REC709[1] + color[2] * REC709[2];
    let curve = tone[0] * factor + tone[1] * y + tone[2] * (y * y);
    color.map(|c| curve + tone[3] * (c - y))
}

/// The part of the rim that is left where the normal's vertical part is `upright`.
fn side_share(upright: f32, power: f32, floor: f32) -> f32 {
    let mut share = 1.0;
    if power > 0.0 {
        share = 0.0;
        if upright > 0.0 {
            share = upright.powf(power);
        }
    }
    floor + (1.0 - floor) * share
}

/// A rim term's strength `depth` px in, 1/e at `width`.
fn fall(depth: f32, width: f32) -> f32 {
    if width <= 0.0 {
        return 0.0;
    }
    (-depth / width).exp()
}

/// What the rim adds to the encoded `color`.
fn rim_light(v: &GlassVarying, color: [f32; 3], depth: f32, upright: f32) -> f32 {
    let (c, factor) = (v.rim_c, v.color_factor);
    let dark = (1.0 - (color[0] + color[1] + color[2]) / 3.0).clamp(0.0, 1.0);
    let line = (c[0] + c[2] * dark) * fall(depth, v.lens_rim[2]);
    let glow = (c[1] + c[3] * dark) * fall(depth, v.lens_rim[3]);
    side_share(upright, v.rim_mix[0], v.rim_mix[1]) * (line + glow) / 255.0 * factor
}

/// `None` where the shader discards.
pub(crate) fn glass_fs_main(
    v: &GlassVarying,
    position: [f32; 2],
    rungs: &LayerRungs,
) -> Option<[f32; 4]> {
    if outside_clip(position, v.clip) {
        return None;
    }
    let local = [position[0] - v.centre[0], position[1] - v.centre[1]];
    let radius = corner_radius(local, v.radii);
    let d = rounded_rect_distance(local, v.half_size, radius);
    let outer = (0.5 - d).clamp(0.0, 1.0);
    if outer == 0.0 {
        return Some([0.0; 4]);
    }
    let depth = (-d).max(0.0);
    let normal = rounded_rect_normal(local, v.half_size, radius);
    let half = v.half_size[0].min(v.half_size[1]);
    let bend = lens_bend(depth, v.lens_rim[0], v.lens_rim[1], half);
    let from = |bend: f32| [0, 1].map(|axis| position[axis] - normal[axis] * bend);
    let sharp = backdrop_at(rungs, v.reads[0], from(bend), (v.sharp_inside, v.offset));
    let blurred = backdrop_at(
        rungs,
        v.reads[1],
        from(bend * v.reads[2]),
        (v.blurred_inside, v.offset),
    );
    let tonal = toned(
        mixed(sharp, blurred, [v.rim_mix[2], v.rim_mix[3]]),
        v.tone,
        v.color_factor,
    );
    let upright = normal[1].abs();
    let rim = rim_light(v, tonal, depth, upright);
    let mut color = tonal.map(|c| srgb_to_linear((c + rim).clamp(0.0, 1.0)));
    let line = band_share(d, v.border_width, outer);
    color = [0, 1, 2].map(|c| color[c] * (1.0 - v.border[3] * line) + v.border[c] * line);
    let [r, g, b] = color.map(|c| c * outer);
    Some([r, g, b, outer].map(|c| c * v.opacity))
}

/// The share of the pixel's covered part that lies under a band `width` px in.
fn band_share(d: f32, width: f32, outer: f32) -> f32 {
    (outer - (0.5 - (d + width)).clamp(0.0, 1.0)) / outer
}
