//! The CPU replica of `shaders/glass.wgsl`: the composite of a glass surface over its blurred
//! backdrop, in `f32`. Each function is named for the shader's and copies it step for step, in the
//! same order of operations; `tests/composite.rs` pins the shader's text, so a change there fails
//! until this file follows.
//!
//! What it does not model: the GPU's `pow`, whose last bits differ from the host's `powf`, and its
//! filter's fixed-point weights. The lens moves the sample by any fraction of a texel, so the weights
//! are not the multiples of 1/4 of the blur; a weight's step of 1/256 moves a blurred backdrop, whose
//! neighbouring texels differ by little, by less than a level.

use super::Texels;
use crate::glass::LENS_BEND;
use crate::instances::GlassInstance;
use crate::testing::reference::shaders::{corner_radius, outside_clip, rounded_rect_distance};

/// What glass.wgsl's `vs_main` hands its fragments, all of it flat.
pub(crate) struct GlassVarying {
    centre: [f32; 2],
    half_size: [f32; 2],
    radii: [f32; 4],
    tint: [f32; 4],
    border: [f32; 4],
    clip: [f32; 4],
    stops_a: [f32; 4],
    stops_b: [f32; 4],
    stops_c: [f32; 4],
    inside: [f32; 4],
    offset: [f32; 2],
    bands: [f32; 4],
    filters: [f32; 4],
    color_factor: f32,
    opacity: f32,
}

/// `vs_main` of glass.wgsl, for the flat outputs. The stops and the two widths are the 48
/// consecutive bytes the shader reads as three vectors. The target's size, which the shader divides
/// by for the sampler's normalised coordinates, has no part here: [`Texels`] is read in texels.
pub(crate) fn glass_vs_main(glass: &GlassInstance) -> GlassVarying {
    let [x, y, w, h] = glass.bounds;
    let half_size = [w * 0.5, h * 0.5];
    let origin = [
        (glass.backdrop_origin & 0xFFFF) as f32,
        (glass.backdrop_origin >> 16) as f32,
    ];
    let place = glass.backdrop;
    let (at, alpha) = (glass.highlight_at, glass.highlight_alpha);
    GlassVarying {
        centre: [x + half_size[0], y + half_size[1]],
        half_size,
        radii: glass.radii,
        tint: glass.tint,
        border: glass.border,
        clip: glass.clip,
        stops_a: [at[0], at[1], at[2], at[3]],
        stops_b: [at[4], alpha[0], alpha[1], alpha[2]],
        stops_c: [
            alpha[3],
            alpha[4],
            glass.highlight_width_px,
            glass.border_width,
        ],
        inside: [
            place[0] + 0.5,
            place[1] + 0.5,
            place[0] + place[2] - 0.5,
            place[1] + place[3] - 0.5,
        ],
        offset: [place[0] - origin[0] + 0.25, place[1] - origin[1] + 0.25],
        bands: glass.bands,
        filters: glass.filter,
        color_factor: glass.color_factor,
        opacity: glass.opacity,
    }
}

/// `LIGHT` of glass.wgsl: the unit vector to the light, at the top left.
#[expect(
    clippy::approx_constant,
    reason = "the shader's literal, which the replica copies digit for digit"
)]
const LIGHT: [f32; 2] = [-0.70710678, -0.70710678];

/// `LUMINANCE` of glass.wgsl.
const LUMINANCE: [f32; 3] = [0.213, 0.715, 0.072];

/// `rounded_rect_normal` of glass.wgsl: the outward unit normal of the rounded rectangle at `p`.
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

/// `lens_bend` of glass.wgsl: how far in along the normal the backdrop is read `depth` px in.
pub(crate) fn lens_bend(depth: f32, lens_px: f32) -> f32 {
    if depth >= lens_px {
        return 0.0;
    }
    let left = 1.0 - depth / lens_px;
    LENS_BEND * lens_px * left * left
}

/// `backdrop_at` of glass.wgsl: the blurred backdrop at the surface position `at`, linear, read
/// from `level`, the layer's target decoded.
fn backdrop_at(v: &GlassVarying, at: [f32; 2], level: &Texels) -> [f32; 3] {
    let texel =
        |axis: usize| (at[axis] * 0.5 + v.offset[axis]).clamp(v.inside[axis], v.inside[axis + 2]);
    let [r, g, b, _] = level.bilinear(texel(0), texel(1));
    [r, g, b]
}

fn srgb_encoded(linear: f32) -> f32 {
    if linear <= 0.0031308 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb_decoded(encoded: f32) -> f32 {
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// `processed` of glass.wgsl: `linear` saturated and lifted on its sRGB-encoded value, back in
/// linear light. `filters` starts with the saturation, the contrast and the brightness.
pub(crate) fn processed(linear: [f32; 3], filters: [f32; 4]) -> [f32; 3] {
    let encoded = linear.map(|c| srgb_encoded(c.clamp(0.0, 1.0)));
    let grey = encoded[0] * LUMINANCE[0] + encoded[1] * LUMINANCE[1] + encoded[2] * LUMINANCE[2];
    encoded.map(|c| {
        let saturated = (grey + (c - grey) * filters[0]).clamp(0.0, 1.0);
        let contrasted = ((saturated - 0.5) * filters[1] + 0.5).clamp(0.0, 1.0);
        srgb_decoded((contrasted * filters[2]).clamp(0.0, 1.0))
    })
}

/// `band_share` of glass.wgsl: the share of the pixel's covered part under a band `width` px in.
fn band_share(d: f32, width: f32, outer: f32) -> f32 {
    (outer - (0.5 - (d + width)).clamp(0.0, 1.0)) / outer
}

/// `glow_fall` of glass.wgsl: the glow's strength `depth` px in.
fn glow_fall(depth: f32, width: f32) -> f32 {
    if depth >= width {
        return 0.0;
    }
    let left = 1.0 - depth / width;
    left * left
}

/// `ramp` of glass.wgsl.
fn ramp(t: f32, low: f32, high: f32, start: f32, end: f32) -> f32 {
    start + (end - start) * ((t - low) / (high - low))
}

/// `highlight_alpha` of glass.wgsl: the highlight's alpha at `t` along its axis.
fn highlight_alpha(t: f32, a: [f32; 4], b: [f32; 4], c: [f32; 4]) -> f32 {
    if t <= a[0] {
        return b[1];
    }
    if t <= a[1] {
        return ramp(t, a[0], a[1], b[1], b[2]);
    }
    if t <= a[2] {
        return ramp(t, a[1], a[2], b[2], b[3]);
    }
    if t <= a[3] {
        return ramp(t, a[2], a[3], b[3], c[0]);
    }
    if t <= b[0] {
        return ramp(t, a[3], b[0], c[0], c[1]);
    }
    c[1]
}

/// `lit` of glass.wgsl: `color` under white of `factor` at `alpha`.
fn lit(color: [f32; 3], factor: f32, alpha: f32) -> [f32; 3] {
    color.map(|c| c + (factor - c) * alpha)
}

/// `fs_main` of glass.wgsl at the surface position `position`, reading the blurred backdrop from
/// `level`: the premultiplied colour it returns, or `None` where it discards.
pub(crate) fn glass_fs_main(
    v: &GlassVarying,
    position: [f32; 2],
    level: &Texels,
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
    let bend = lens_bend(depth, v.filters[3]);
    let bent = [
        position[0] - normal[0] * bend,
        position[1] - normal[1] * bend,
    ];
    let seen = processed(backdrop_at(v, bent, level), v.filters);
    let mut color = [0, 1, 2].map(|c| v.tint[c] + seen[c] * (1.0 - v.tint[3]));
    color = lit(
        color,
        v.color_factor,
        v.bands[3] * glow_fall(depth, v.bands[2]),
    );
    let facing = (normal[0] * LIGHT[0] + normal[1] * LIGHT[1]).max(0.0);
    let specular = v.bands[1] * facing * band_share(d, v.bands[0], outer);
    color = lit(color, v.color_factor, specular);
    let line = band_share(d, v.stops_c[3], outer);
    color = [0, 1, 2].map(|c| color[c] * (1.0 - v.border[3] * line) + v.border[c] * line);
    let t = 0.5 + 0.5 * (local[0] + local[1]) / (v.half_size[0] + v.half_size[1]);
    let rim = highlight_alpha(t, v.stops_a, v.stops_b, v.stops_c);
    color = lit(
        color,
        v.color_factor,
        rim * band_share(d, v.stops_c[2], outer),
    );
    let [r, g, b] = color.map(|c| c * outer);
    Some([r, g, b, outer].map(|c| c * v.opacity))
}
