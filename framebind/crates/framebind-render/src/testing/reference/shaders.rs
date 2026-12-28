//! CPU replicas of the shaders in `f32`. A function named for a WGSL function copies it step for
//! step, in the same order of operations. The tests hold a copy of each function's WGSL text and
//! fail when the shader changes.
//!
//! - `*_fs_main` copies a fragment stage, and `*_shade` its lines after the clip test, which are
//!   the whole fragment stage of the clamped shaders.
//! - `*_fs_main_at`, `glyph_fs_main` and `color_glyph_fs_main` take `local` or `uv` as an argument,
//!   for the shaders that interpolate it. The others compute it from the pixel centre, as the
//!   position shaders do.

use super::atlas::ReferenceAtlas;
use super::blend::srgb;
use super::pictures::{PictureForm, PictureTexture};
use crate::color::srgb_to_linear;
use crate::geometry::Rect;
use crate::instances::PictureInstance;
use crate::instances::{
    ColorGlyphInstance, GlyphInstance, LineInstance, OpaqueInstance, QuadInstance, ShadowInstance,
};
use crate::scene::LINE_FEATHER_PAD;

/// Which `surface_px` a pass's shaders have: how a position on the target becomes one on the
/// surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SurfacePx {
    /// The target is the surface.
    MainPass,
    /// The target is a glass page, whose corner lies at this position on the surface
    /// (`surface_origin`).
    #[cfg(any(test, feature = "glass"))]
    Page([f32; 2]),
}

impl SurfacePx {
    /// In the main pass this is `position` itself, bit for bit.
    pub(crate) fn of(self, position: [f32; 2]) -> [f32; 2] {
        match self {
            SurfacePx::MainPass => position,
            #[cfg(any(test, feature = "glass"))]
            SurfacePx::Page(origin) => [0, 1].map(|axis| position[axis] + origin[axis]),
        }
    }

    /// The surface position of the target's corner.
    pub(super) fn origin(self) -> [f64; 2] {
        match self {
            SurfacePx::MainPass => [0.0; 2],
            #[cfg(any(test, feature = "glass"))]
            SurfacePx::Page(origin) => origin.map(f64::from),
        }
    }
}

/// `outside_clip` of common.wgsl. The left and top edges of `clip` are inside.
pub(crate) fn outside_clip(position: [f32; 2], clip: [f32; 4]) -> bool {
    position[0] < clip[0]
        || position[1] < clip[1]
        || position[0] >= clip[0] + clip[2]
        || position[1] >= clip[1] + clip[3]
}

/// `snap_clip` of clamp.wgsl, tested against its Rust twin `clip::snap_clip`.
#[cfg(test)]
pub(crate) fn snap_clip_wgsl(clip: [f32; 4], viewport: [f32; 2]) -> [f32; 4] {
    // The first pixel whose centre is not before the edge.
    let first_kept = |edge: f32, limit: f32| clamp_wgsl((edge - 0.5).ceil(), 0.0, limit);
    let first = [0, 1].map(|a| first_kept(clip[a], viewport[a]));
    // The sum is rounded to `f32` first, as in `outside_clip`.
    let past = [0, 1].map(|a| first_kept(clip[a] + clip[a + 2], viewport[a]));
    let size = [0, 1].map(|a| (past[a] - first[a]).max(0.0));
    if size[0] == 0.0 || size[1] == 0.0 {
        return [0.0; 4];
    }
    [first[0], first[1], size[0], size[1]]
}

/// The flat outputs of quad.wgsl's `vs_main`. `centre` stands in for `local`.
pub(crate) struct QuadVarying {
    centre: [f32; 2],
    half_size: [f32; 2],
    radii: [f32; 4],
    fill: [f32; 4],
    border: [f32; 4],
    border_width: f32,
    clip: [f32; 4],
}

pub(crate) fn quad_vs_main(quad: &QuadInstance) -> QuadVarying {
    let [x, y, w, h] = quad.bounds;
    let half_size = [w * 0.5, h * 0.5];
    QuadVarying {
        centre: [x + half_size[0], y + half_size[1]],
        half_size,
        radii: quad.radii,
        fill: quad.fill,
        border: quad.border,
        border_width: quad.border_width,
        clip: quad.clip,
    }
}

/// Radii are top-left, top-right, bottom-right, bottom-left.
pub(crate) fn corner_radius(p: [f32; 2], radii: [f32; 4]) -> f32 {
    if p[1] < 0.0 {
        return if p[0] < 0.0 { radii[0] } else { radii[1] };
    }
    if p[0] < 0.0 { radii[3] } else { radii[2] }
}

/// The signed distance to a rounded rectangle centred on the origin, negative inside.
pub(crate) fn rounded_rect_distance(p: [f32; 2], half_size: [f32; 2], radius: f32) -> f32 {
    let r = radius.min(half_size[0].min(half_size[1]));
    let q = [p[0].abs() - half_size[0] + r, p[1].abs() - half_size[1] + r];
    let (mx, my) = (q[0].max(0.0), q[1].max(0.0));
    (mx * mx + my * my).sqrt() + q[0].max(q[1]).min(0.0) - r
}

impl QuadVarying {
    pub(crate) fn position_local(&self, position: [f32; 2]) -> [f32; 2] {
        [position[0] - self.centre[0], position[1] - self.centre[1]]
    }
}

/// `fs_main` of quad_position.wgsl. `None` where it discards.
pub(crate) fn quad_fs_main(v: &QuadVarying, position: [f32; 2]) -> Option<[f32; 4]> {
    quad_fs_main_at(v, position, v.position_local(position))
}

/// `fs_main` of quad.wgsl with an interpolated `local`.
pub(crate) fn quad_fs_main_at(
    v: &QuadVarying,
    position: [f32; 2],
    local: [f32; 2],
) -> Option<[f32; 4]> {
    if outside_clip(position, v.clip) {
        return None;
    }
    Some(quad_shade(v, local))
}

/// The lines of quad.wgsl's `fs_main` after its clip test.
pub(crate) fn quad_shade(v: &QuadVarying, local: [f32; 2]) -> [f32; 4] {
    let d = rounded_rect_distance(local, v.half_size, corner_radius(local, v.radii));
    let outer = (0.5 - d).clamp(0.0, 1.0);
    let inner = (0.5 - (d + v.border_width)).clamp(0.0, 1.0);
    [0, 1, 2, 3].map(|c| v.fill[c] * inner + v.border[c] * (outer - inner))
}

/// The flat outputs of glyph.wgsl's `vs_main`.
pub(crate) struct GlyphVarying {
    uv: [f32; 4],
    atlas_size: f32,
    color: [f32; 4],
    clip: [f32; 4],
    scaled: bool,
}

/// `atlas_size` is the push constant, the atlas's side.
pub(crate) fn glyph_vs_main(glyph: &GlyphInstance, atlas_size: f32) -> GlyphVarying {
    GlyphVarying {
        uv: glyph.uv,
        atlas_size,
        color: glyph.color,
        clip: glyph.clip,
        scaled: is_scaled(glyph.bounds, glyph.uv),
    }
}

impl GlyphVarying {
    #[cfg(test)]
    pub(crate) fn is_scaled(&self) -> bool {
        self.scaled
    }

    /// The `uv` that `vs_main` writes at a strip corner.
    pub(crate) fn corner_uv(&self, corner: [f32; 2]) -> [f32; 2] {
        corner_uv(self.uv, self.atlas_size, corner)
    }
}

fn corner_uv(source: [f32; 4], atlas_size: f32, corner: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|i| (source[i] + corner[i] * source[i + 2]) / atlas_size)
}

/// `scaled` of the glyph shaders: the quad and its source differ in size. A glyph drawn 1:1 keeps
/// the nearest sampler.
fn is_scaled(bounds: [f32; 4], uv: [f32; 4]) -> bool {
    bounds[2] != uv[2] || bounds[3] != uv[3]
}

fn grey_coverage(atlas: &ReferenceAtlas, uv: [f32; 2], atlas_size: f32, linear: bool) -> f32 {
    let channels = |x, y| [f32::from(atlas.texel(x, y)[0]) / 255.0, 0.0, 0.0, 0.0];
    sample_texture(uv, [atlas_size; 2], linear, channels)[0]
}

/// Straight colour in linear light.
fn colour_texel(atlas: &ReferenceAtlas, uv: [f32; 2], atlas_size: f32, linear: bool) -> [f32; 4] {
    let tables = srgb();
    let channels = |x, y| {
        let bytes = atlas.texel(x, y);
        let rgb = [0, 1, 2].map(|c| tables.decode(bytes[c]));
        [rgb[0], rgb[1], rgb[2], f32::from(bytes[3]) / 255.0]
    };
    sample_texture(uv, [atlas_size; 2], linear, channels)
}

/// `fs_main` of glyph.wgsl with an interpolated `uv`.
pub(crate) fn glyph_fs_main(
    v: &GlyphVarying,
    position: [f32; 2],
    uv: [f32; 2],
    atlas: &ReferenceAtlas,
) -> Option<[f32; 4]> {
    if outside_clip(position, v.clip) {
        return None;
    }
    let coverage = grey_coverage(atlas, uv, v.atlas_size, v.scaled);
    Some(v.color.map(|c| c * coverage))
}

/// The flat outputs of glyph_position.wgsl's `vs_main`.
pub(crate) struct GlyphPositionVarying {
    bounds: [f32; 4],
    uv_rect: [f32; 4],
    atlas_size: f32,
    color: [f32; 4],
    clip: [f32; 4],
    scaled: bool,
}

pub(crate) fn glyph_position_vs_main(
    glyph: &GlyphInstance,
    atlas_size: f32,
) -> GlyphPositionVarying {
    GlyphPositionVarying {
        bounds: glyph.bounds,
        uv_rect: glyph.uv.map(|u| u / atlas_size),
        atlas_size,
        color: glyph.color,
        clip: glyph.clip,
        scaled: is_scaled(glyph.bounds, glyph.uv),
    }
}

/// `uv` as the position shaders compute it from the pixel centre.
fn position_uv(bounds: [f32; 4], uv_rect: [f32; 4], position: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|i| uv_rect[i] + (position[i] - bounds[i]) / bounds[i + 2] * uv_rect[i + 2])
}

impl GlyphPositionVarying {
    #[cfg(test)]
    pub(crate) fn is_scaled(&self) -> bool {
        self.scaled
    }

    pub(crate) fn uv_at(&self, position: [f32; 2]) -> [f32; 2] {
        position_uv(self.bounds, self.uv_rect, position)
    }
}

/// `fs_main` of glyph_position.wgsl.
pub(crate) fn glyph_position_fs_main(
    v: &GlyphPositionVarying,
    position: [f32; 2],
    atlas: &ReferenceAtlas,
) -> Option<[f32; 4]> {
    if outside_clip(position, v.clip) {
        return None;
    }
    Some(glyph_position_shade(v, position, atlas))
}

/// The lines of glyph_position.wgsl's `fs_main` after its clip test.
pub(crate) fn glyph_position_shade(
    v: &GlyphPositionVarying,
    position: [f32; 2],
    atlas: &ReferenceAtlas,
) -> [f32; 4] {
    let coverage = grey_coverage(atlas, v.uv_at(position), v.atlas_size, v.scaled);
    v.color.map(|c| c * coverage)
}

/// The flat outputs of color_glyph.wgsl's `vs_main`.
pub(crate) struct ColorGlyphVarying {
    uv: [f32; 4],
    atlas_size: f32,
    clip: [f32; 4],
    opacity: f32,
    scaled: bool,
    color_factor: f32,
}

pub(crate) fn color_glyph_vs_main(
    glyph: &ColorGlyphInstance,
    atlas_size: f32,
) -> ColorGlyphVarying {
    ColorGlyphVarying {
        uv: glyph.uv,
        atlas_size,
        clip: glyph.clip,
        opacity: glyph.opacity,
        scaled: is_scaled(glyph.bounds, glyph.uv),
        color_factor: glyph.color_factor,
    }
}

impl ColorGlyphVarying {
    #[cfg(test)]
    pub(crate) fn is_scaled(&self) -> bool {
        self.scaled
    }

    pub(crate) fn corner_uv(&self, corner: [f32; 2]) -> [f32; 2] {
        corner_uv(self.uv, self.atlas_size, corner)
    }
}

/// `texel` is straight and linear. It is filtered straight, so a scaled glyph's edge beside
/// transparent black is darker than a premultiplied blend would give.
fn color_glyph_color(texel: [f32; 4], opacity: f32, factor: f32) -> [f32; 4] {
    let alpha = texel[3];
    [
        texel[0] * alpha * factor,
        texel[1] * alpha * factor,
        texel[2] * alpha * factor,
        alpha,
    ]
    .map(|c| c * opacity)
}

/// `fs_main` of color_glyph.wgsl with an interpolated `uv`.
pub(crate) fn color_glyph_fs_main(
    v: &ColorGlyphVarying,
    position: [f32; 2],
    uv: [f32; 2],
    atlas: &ReferenceAtlas,
) -> Option<[f32; 4]> {
    if outside_clip(position, v.clip) {
        return None;
    }
    let texel = colour_texel(atlas, uv, v.atlas_size, v.scaled);
    Some(color_glyph_color(texel, v.opacity, v.color_factor))
}

/// The flat outputs of color_glyph_position.wgsl's `vs_main`.
pub(crate) struct ColorGlyphPositionVarying {
    bounds: [f32; 4],
    uv_rect: [f32; 4],
    atlas_size: f32,
    clip: [f32; 4],
    opacity: f32,
    scaled: bool,
    color_factor: f32,
}

pub(crate) fn color_glyph_position_vs_main(
    glyph: &ColorGlyphInstance,
    atlas_size: f32,
) -> ColorGlyphPositionVarying {
    ColorGlyphPositionVarying {
        bounds: glyph.bounds,
        uv_rect: glyph.uv.map(|u| u / atlas_size),
        atlas_size,
        clip: glyph.clip,
        opacity: glyph.opacity,
        scaled: is_scaled(glyph.bounds, glyph.uv),
        color_factor: glyph.color_factor,
    }
}

impl ColorGlyphPositionVarying {
    #[cfg(test)]
    pub(crate) fn is_scaled(&self) -> bool {
        self.scaled
    }

    pub(crate) fn uv_at(&self, position: [f32; 2]) -> [f32; 2] {
        position_uv(self.bounds, self.uv_rect, position)
    }
}

/// `fs_main` of color_glyph_position.wgsl.
pub(crate) fn color_glyph_position_fs_main(
    v: &ColorGlyphPositionVarying,
    position: [f32; 2],
    atlas: &ReferenceAtlas,
) -> Option<[f32; 4]> {
    if outside_clip(position, v.clip) {
        return None;
    }
    Some(color_glyph_position_shade(v, position, atlas))
}

/// The lines of color_glyph_position.wgsl's `fs_main` after its clip test.
pub(crate) fn color_glyph_position_shade(
    v: &ColorGlyphPositionVarying,
    position: [f32; 2],
    atlas: &ReferenceAtlas,
) -> [f32; 4] {
    let texel = colour_texel(atlas, v.uv_at(position), v.atlas_size, v.scaled);
    color_glyph_color(texel, v.opacity, v.color_factor)
}

/// The quad that shadow.wgsl's `vs_main` draws: the bounds grown by 3 sigma.
pub(crate) fn shadow_vs_main(shadow: &ShadowInstance) -> Rect {
    let spread = 3.0 * shadow.blur.max(0.0);
    let [x, y, w, h] = shadow.bounds;
    Rect {
        x: x - spread,
        y: y - spread,
        w: w + 2.0 * spread,
        h: h + 2.0 * spread,
    }
}

/// The flat outputs of shadow.wgsl's `vs_main`. `centre` stands in for `local`.
pub(crate) struct ShadowVarying {
    centre: [f32; 2],
    half_size: [f32; 2],
    color: [f32; 4],
    radius: f32,
    sigma: f32,
    clip: [f32; 4],
}

pub(crate) fn shadow_flat_outputs(shadow: &ShadowInstance) -> ShadowVarying {
    // Keeps the maths finite for a blur of 0, which draws a hard edge.
    const MIN_SIGMA: f32 = 0.001;
    let [x, y, w, h] = shadow.bounds;
    let half_size = [w * 0.5, h * 0.5];
    ShadowVarying {
        centre: [x + half_size[0], y + half_size[1]],
        half_size,
        color: shadow.color,
        radius: shadow.radius.min(half_size[0].min(half_size[1])),
        sigma: shadow.blur.max(MIN_SIGMA),
        clip: shadow.clip,
    }
}

fn gaussian(x: f32, sigma: f32) -> f32 {
    // The shader's `PI`, 3.141592653589793, as an `f32`.
    use std::f32::consts::PI;
    (-(x * x) / (2.0 * sigma * sigma)).exp() / ((2.0 * PI).sqrt() * sigma)
}

/// WGSL's `sign`, which is 0 at 0. Rust's `signum` gives 1.
fn sign(v: f32) -> f32 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// The Abramowitz and Stegun approximation of erf, two values at once.
fn erf2(v: [f32; 2]) -> [f32; 2] {
    v.map(|v| {
        let s = sign(v);
        let a = v.abs();
        let mut x = 1.0 + (0.278393 + (0.230389 + 0.000972 * a + 0.078108 * a * a) * a) * a;
        x *= x;
        s - s / (x * x)
    })
}

/// The blurred coverage along x of the row at height `y`.
fn shadow_x(x: f32, y: f32, sigma: f32, radius: f32, half_size: [f32; 2]) -> f32 {
    let delta = (half_size[1] - radius - y.abs()).min(0.0);
    let curved = half_size[0] - radius + 0.0f32.max(radius * radius - delta * delta).sqrt();
    let scale = 0.5f32.sqrt() / sigma;
    let integral = erf2([(x - curved) * scale, (x + curved) * scale]).map(|e| 0.5 + 0.5 * e);
    integral[1] - integral[0]
}

/// `min(max(e, low), high)`, which is WGSL's `clamp` for `low <= high`. Otherwise WGSL leaves the
/// result undefined, and `f32::clamp` panics. A shadow of negative height gets there.
fn clamp_wgsl(e: f32, low: f32, high: f32) -> f32 {
    e.max(low).min(high)
}

impl ShadowVarying {
    pub(crate) fn position_local(&self, position: [f32; 2]) -> [f32; 2] {
        [position[0] - self.centre[0], position[1] - self.centre[1]]
    }
}

/// `fs_main` of shadow_position.wgsl. `None` where it discards.
pub(crate) fn shadow_fs_main(v: &ShadowVarying, position: [f32; 2]) -> Option<[f32; 4]> {
    shadow_fs_main_at(v, position, v.position_local(position))
}

/// `fs_main` of shadow.wgsl with an interpolated `local`.
pub(crate) fn shadow_fs_main_at(
    v: &ShadowVarying,
    position: [f32; 2],
    p: [f32; 2],
) -> Option<[f32; 4]> {
    if outside_clip(position, v.clip) {
        return None;
    }
    Some(shadow_shade(v, p))
}

/// The lines of shadow.wgsl's `fs_main` after its clip test.
pub(crate) fn shadow_shade(v: &ShadowVarying, p: [f32; 2]) -> [f32; 4] {
    let alpha = shadow_alpha(p, v.sigma, v.radius, v.half_size);
    v.color.map(|c| c * alpha)
}

/// The blurred coverage of a rectangle with square corners, exact along each axis.
fn blurred_rect(p: [f32; 2], sigma: f32, half_size: [f32; 2]) -> f32 {
    let scale = 0.5f32.sqrt() / sigma;
    let along = |x: f32, half: f32| {
        let [low, high] = erf2([(x - half) * scale, (x + half) * scale]);
        high - low
    };
    0.25 * along(p[0], half_size[0]) * along(p[1], half_size[1])
}

/// Whether `p` is farther than `radius + 3 sigma` from the corners along an edge.
fn on_straight_edge(p: [f32; 2], sigma: f32, radius: f32, half_size: [f32; 2]) -> bool {
    let reach = [
        half_size[0] - (radius + 3.0 * sigma),
        half_size[1] - (radius + 3.0 * sigma),
    ];
    radius >= 0.0 && (p[0].abs() <= reach[0] || p[1].abs() <= reach[1])
}

/// The closed form along a straight edge, four samples near a corner.
fn shadow_alpha(p: [f32; 2], sigma: f32, radius: f32, half_size: [f32; 2]) -> f32 {
    if on_straight_edge(p, sigma, radius, half_size) {
        blurred_rect(p, sigma, half_size)
    } else {
        four_samples(p, sigma, radius, half_size)
    }
}

/// The Gaussian sampled down the column at four points, with the blur along the row exact.
pub(crate) fn four_samples(p: [f32; 2], sigma: f32, radius: f32, half_size: [f32; 2]) -> f32 {
    let low = p[1] - half_size[1];
    let high = p[1] + half_size[1];
    let start = clamp_wgsl(-3.0 * sigma, low, high);
    let end = clamp_wgsl(3.0 * sigma, low, high);
    let step = (end - start) / 4.0;
    let mut y = start + step * 0.5;
    let mut alpha = 0.0;
    for _ in 0..4 {
        alpha += shadow_x(p[0], p[1] - y, sigma, radius, half_size) * gaussian(y, sigma) * step;
        y += step;
    }
    alpha
}

pub(crate) fn unit_corner(vertex_index: u32) -> [f32; 2] {
    [(vertex_index & 1) as f32, ((vertex_index >> 1) & 1) as f32]
}

/// The pixel position at which `vs_main` of line.wgsl puts a strip vertex.
pub(crate) fn line_vertex(l: &LineInstance, vertex_index: u32) -> [f32; 2] {
    let [ax, ay, bx, by] = l.points;
    let (dx, dy) = (bx - ax, by - ay);
    let len = (dx * dx + dy * dy).sqrt();
    let dir = if len > 0.0 {
        [dx / len, dy / len]
    } else {
        [1.0, 0.0]
    };
    let normal = [-dir[1], dir[0]];
    let pad = l.half_width + LINE_FEATHER_PAD;
    let corner = unit_corner(vertex_index);
    let along = -pad + corner[0] * (len + 2.0 * pad);
    let across = -pad + corner[1] * (2.0 * pad);
    [
        ax + dir[0] * along + normal[0] * across,
        ay + dir[1] * along + normal[1] * across,
    ]
}

/// The coverage that line.wgsl's `fs_main` computes at `p`.
pub(crate) fn line_coverage(l: &LineInstance, p: [f32; 2]) -> f32 {
    let [ax, ay, bx, by] = l.points;
    let (pax, pay) = (p[0] - ax, p[1] - ay);
    let (bax, bay) = (bx - ax, by - ay);
    let len2 = bax * bax + bay * bay;
    let t = if len2 > 0.0 {
        ((pax * bax + pay * bay) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (qx, qy) = (pax - bax * t, pay - bay * t);
    let d = (qx * qx + qy * qy).sqrt() - l.half_width;
    (0.5 - d).clamp(0.0, 1.0)
}

/// `fs_main` of line.wgsl. `None` where it discards.
pub(crate) fn line_fs_main(l: &LineInstance, position: [f32; 2]) -> Option<[f32; 4]> {
    if outside_clip(position, l.clip) {
        return None;
    }
    Some(line_shade(l, position))
}

/// The lines of line.wgsl's `fs_main` after its clip test.
pub(crate) fn line_shade(l: &LineInstance, position: [f32; 2]) -> [f32; 4] {
    let coverage = line_coverage(l, position);
    l.color.map(|c| c * coverage)
}

/// Whether `p` lies in the rotated rectangle of the line, the pixels a rasteriser shades.
pub(crate) fn line_quad_contains(l: &LineInstance, p: [f32; 2]) -> bool {
    let [origin, along_end, across_end] = [0, 1, 2].map(|i| line_vertex(l, i));
    let (along, across) = (
        [along_end[0] - origin[0], along_end[1] - origin[1]],
        [across_end[0] - origin[0], across_end[1] - origin[1]],
    );
    let from_origin = [p[0] - origin[0], p[1] - origin[1]];
    let share = |edge: [f32; 2]| {
        (from_origin[0] * edge[0] + from_origin[1] * edge[1])
            / (edge[0] * edge[0] + edge[1] * edge[1])
    };
    (0.0..=1.0).contains(&share(along)) && (0.0..=1.0).contains(&share(across))
}

fn min_max(values: [f32; 4]) -> (f32, f32) {
    values
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        })
}

/// The rectangle around the line's four vertices, in px.
pub(crate) fn line_quad_bounds(l: &LineInstance) -> Rect {
    let corners = [0, 1, 2, 3].map(|i| line_vertex(l, i));
    let (x0, x1) = min_max(corners.map(|c| c[0]));
    let (y0, y1) = min_max(corners.map(|c| c[1]));
    Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    }
}

/// What opaque.wgsl's `vs_main` returns: the clip-space position, with the depth of the instance's
/// number, and the flat fill.
pub(crate) struct OpaqueVarying {
    pub(crate) position: [f32; 4],
    pub(crate) fill: [f32; 4],
}

/// `to_clip` of common.wgsl is inline.
pub(crate) fn opaque_vs_main(
    opaque: &OpaqueInstance,
    vertex_index: u32,
    viewport: [f32; 2],
) -> OpaqueVarying {
    let corner = unit_corner(vertex_index);
    let origin = [f32::from(opaque.rect[0]), f32::from(opaque.rect[1])];
    let size = [f32::from(opaque.rect[2]), f32::from(opaque.rect[3])];
    let pixel = [0, 1].map(|a| origin[a] + corner[a] * size[a]);
    let [x, y] = [0, 1].map(|a| pixel[a] / viewport[a] * 2.0 - 1.0);
    OpaqueVarying {
        position: [x, y, 1.0 - 2.0 * opaque.sequence as f32 / 65535.0, 1.0],
        fill: opaque.fill,
    }
}

pub(crate) fn opaque_fs_main(v: &OpaqueVarying) -> [f32; 4] {
    v.fill
}

/// `sequence_z` of depth.wgsl, in the same order of operations as [`opaque_vs_main`].
#[cfg(test)]
pub(crate) fn sequence_z(sequence: u32) -> f32 {
    1.0 - 2.0 * sequence as f32 / 65535.0
}

/// The depth that quad_depth.wgsl writes.
#[cfg(test)]
pub(crate) fn quad_depth_z(quad: &QuadInstance) -> f32 {
    sequence_z(quad.sequence)
}

/// The depth that shadow_depth.wgsl writes.
#[cfg(test)]
pub(crate) fn shadow_depth_z(shadow: &ShadowInstance) -> f32 {
    sequence_z(shadow.sequence)
}

/// The depth that line_clamped_depth.wgsl and line_depth.wgsl write.
#[cfg(test)]
pub(crate) fn line_depth_z(line: &LineInstance) -> f32 {
    sequence_z(line.sequence)
}

/// The depth that color_glyph_depth.wgsl writes.
#[cfg(test)]
pub(crate) fn color_glyph_depth_z(glyph: &ColorGlyphInstance) -> f32 {
    sequence_z(glyph.sequence)
}

/// The depth that glyph_depth.wgsl writes. A grey glyph has no number of its own, so it takes its
/// batch's from the push constants.
#[cfg(test)]
pub(crate) fn glyph_depth_z(sequence_base: u32) -> f32 {
    sequence_z(sequence_base)
}

/// The flat outputs of the picture shaders' `vs_main`. The snapshot test of these shaders is in
/// `src/shaders/pictures/tests.rs`.
pub(crate) struct PictureVarying {
    bounds: [f32; 4],
    centre: [f32; 2],
    half_size: [f32; 2],
    radii: [f32; 4],
    uv: [f32; 4],
    size: [f32; 2],
    clip: [f32; 4],
    opacity: f32,
    color_factor: f32,
    scaled: bool,
    form: PictureForm,
}

/// `size` is the slot texture's size in texels, `form` the colour form of the pipeline.
pub(crate) fn picture_vs_main(
    picture: &PictureInstance,
    size: [f32; 2],
    form: PictureForm,
) -> PictureVarying {
    let [x, y, w, h] = picture.bounds;
    let half_size = [w * 0.5, h * 0.5];
    PictureVarying {
        bounds: picture.bounds,
        centre: [x + half_size[0], y + half_size[1]],
        half_size,
        radii: picture.radii,
        uv: picture.uv,
        size,
        clip: picture.clip,
        opacity: picture.opacity,
        color_factor: picture.color_factor,
        scaled: is_scaled(picture.bounds, picture.uv),
        form,
    }
}

impl PictureVarying {
    pub(crate) fn position_local(&self, position: [f32; 2]) -> [f32; 2] {
        [position[0] - self.centre[0], position[1] - self.centre[1]]
    }

    /// The pixel's place in the picture, carried into the source rectangle, in texels.
    pub(crate) fn position_texel(&self, position: [f32; 2]) -> [f32; 2] {
        let (b, uv) = (self.bounds, self.uv);
        [0, 1].map(|i| uv[i] + (position[i] - b[i]) / b[i + 2] * uv[i + 2])
    }

    /// The `local` that the interpolating `vs_main` writes at a strip corner.
    pub(crate) fn corner_local(&self, corner: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| (corner[i] - 0.5) * self.bounds[i + 2])
    }

    /// The texel position that the interpolating `vs_main` writes at a strip corner. It is not
    /// normalised, so the fragment stage can hold it inside the source rectangle.
    pub(crate) fn corner_texel(&self, corner: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| self.uv[i] + corner[i] * self.uv[i + 2])
    }
}

/// `fs_main` of picture_position.wgsl. `None` where it discards.
pub(crate) fn picture_fs_main(
    v: &PictureVarying,
    position: [f32; 2],
    texture: &PictureTexture,
) -> Option<[f32; 4]> {
    let (local, texel) = (v.position_local(position), v.position_texel(position));
    picture_fs_main_at(v, position, local, texel, texture)
}

/// `fs_main` of picture.wgsl with an interpolated `local` and texel position.
pub(crate) fn picture_fs_main_at(
    v: &PictureVarying,
    position: [f32; 2],
    local: [f32; 2],
    texel: [f32; 2],
    texture: &PictureTexture,
) -> Option<[f32; 4]> {
    if outside_clip(position, v.clip) {
        return None;
    }
    Some(picture_shade(v, local, texel, texture))
}

/// The lines of the picture shaders' `fs_main` after the clip test.
pub(crate) fn picture_shade(
    v: &PictureVarying,
    local: [f32; 2],
    texel: [f32; 2],
    texture: &PictureTexture,
) -> [f32; 4] {
    let coverage = rounded_coverage(local, v.half_size, v.radii);
    let at = inset_texel(texel, v.uv);
    let normalised = [at[0] / v.size[0], at[1] / v.size[1]];
    let c = picture_colour(texture, normalised, v);
    [
        c[0] * v.color_factor,
        c[1] * v.color_factor,
        c[2] * v.color_factor,
        c[3],
    ]
    .map(|channel| channel * v.opacity * coverage)
}

/// The fill coverage of quad.wgsl without a border.
fn rounded_coverage(local: [f32; 2], half_size: [f32; 2], radii: [f32; 4]) -> f32 {
    let d = rounded_rect_distance(local, half_size, corner_radius(local, radii));
    (0.5 - d).clamp(0.0, 1.0)
}

/// `texel` held half a texel inside the source rectangle, so a bilinear sample reads nothing past
/// it. A side under one texel is read at its middle. Rounding can make the low bound pass the high
/// one, which WGSL's `clamp` does not allow.
fn inset_texel(texel: [f32; 2], uv: [f32; 4]) -> [f32; 2] {
    [0, 1].map(|i| {
        let inset = (uv[i + 2] * 0.5).min(0.5);
        clamp_wgsl(texel[i], uv[i] + inset, uv[i] + uv[i + 2] - inset)
    })
}

/// What a sampler reads at `uv` of a texture of `size` texels: the nearest texel, or with `linear`
/// the bilinear blend, both clamped to the edge. `fetch` gives decoded channels, as the format
/// decodes before it filters.
fn sample_texture(
    uv: [f32; 2],
    size: [f32; 2],
    linear: bool,
    fetch: impl Fn(u32, u32) -> [f32; 4],
) -> [f32; 4] {
    let last = [size[0] - 1.0, size[1] - 1.0];
    if !linear {
        let x = (uv[0] * size[0]).floor().clamp(0.0, last[0]) as u32;
        let y = (uv[1] * size[1]).floor().clamp(0.0, last[1]) as u32;
        return fetch(x, y);
    }
    let at = [uv[0] * size[0] - 0.5, uv[1] * size[1] - 0.5];
    let base = at.map(f32::floor);
    let weight = [at[0] - base[0], at[1] - base[1]];
    let texel = |dx: f32, dy: f32| {
        let x = (base[0] + dx).clamp(0.0, last[0]) as u32;
        let y = (base[1] + dy).clamp(0.0, last[1]) as u32;
        fetch(x, y)
    };
    let (a, b, c, d) = (
        texel(0.0, 0.0),
        texel(1.0, 0.0),
        texel(0.0, 1.0),
        texel(1.0, 1.0),
    );
    [0, 1, 2, 3].map(|i| {
        let top = a[i] * (1.0 - weight[0]) + b[i] * weight[0];
        let bottom = c[i] * (1.0 - weight[0]) + d[i] * weight[0];
        top * (1.0 - weight[1]) + bottom * weight[1]
    })
}

/// The premultiplied, linear colour of a picture at `uv`.
///
/// - Form U (`R8G8B8A8_UNORM`): the sampler filters the encoded premultiplied bytes, and the shader
///   decodes the result. A transparent texel does not darken its neighbour.
/// - Form S (`R8G8B8A8_SRGB`): the sampler decodes each texel before it filters. The format decodes
///   premultiplied channels, so a texel of partial alpha is darker than in form U.
fn picture_colour(texture: &PictureTexture, uv: [f32; 2], v: &PictureVarying) -> [f32; 4] {
    match v.form {
        PictureForm::Unorm => {
            let bytes = |x, y| texture.texel(x, y).map(|b| f32::from(b) / 255.0);
            unpremultiplied_decode(sample_texture(uv, v.size, v.scaled, bytes))
        }
        #[cfg(any(test, feature = "lab"))]
        PictureForm::Srgb => {
            let tables = srgb();
            let decoded = |x, y| {
                let b = texture.texel(x, y);
                let rgb = [0, 1, 2].map(|c| tables.decode(b[c]));
                [rgb[0], rgb[1], rgb[2], f32::from(b[3]) / 255.0]
            };
            sample_texture(uv, v.size, v.scaled, decoded)
        }
    }
}

/// The straight colour (`s.rgb / s.a`, at most 1) decoded and premultiplied again.
fn unpremultiplied_decode(s: [f32; 4]) -> [f32; 4] {
    let alpha = s[3];
    if alpha <= 0.0 {
        return [0.0; 4];
    }
    let rgb = [0, 1, 2].map(|c| srgb_to_linear((s[c] / alpha).min(1.0)) * alpha);
    [rgb[0], rgb[1], rgb[2], alpha]
}
