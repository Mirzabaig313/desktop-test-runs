//! CPU replicas of the shaders' maths, in `f32`. A function named for a WGSL function (`vs_main`,
//! `fs_main`, `gaussian`, `erf2`, `shadow_x`, `blurred_rect`, `on_straight_edge`, `four_samples`,
//! `shadow_alpha`, `corner_radius`, `rounded_rect_distance`, `outside_clip`, `unit_corner`)
//! copies it step for step, in the same order of operations; a snapshot test of each such
//! function's source (`src/testing/reference/tests/`) fails when the shader changes. The
//! others are glue the shaders do not have as functions: `line_vertex` and `line_coverage`
//! copy `vs_main` and the maths of `fs_main`, `texel_at` is the sampling both glyph kinds
//! share, `shadow_flat_outputs` is `vs_main`'s flat outputs, and `line_quad_bounds` bounds the
//! line's quad.
//!
//! Two routings of what a vertex shader interpolates (`local` of a quad or a shadow, `uv` of a
//! glyph). `quad_fs_main`, `shadow_fs_main`, `glyph_fs_main` and `color_glyph_fs_main` copy the
//! fragment stages of today's shaders and take that value as an argument, so a caller can hand
//! them an interpolated one (`coordinates.rs`). `QuadVarying::position_local`,
//! `ShadowVarying::position_local` and the `*_position_*` functions of the glyph kinds compute it
//! from the pixel centre, as the position variants (`shaders/*_position.wgsl`) do: their `fs_main`
//! is the same lines with `local` or `uv` computed first. In exact arithmetic the two routings are
//! equal; the GPU's interpolator rounds, and `coordinates.rs` models that rounding in `f32`
//! only.
//!
//! `SurfacePx::of` copies `surface_px` of common.wgsl and of the backdrop variants
//! (`shaders/backdrop.rs`): the rasteriser (`raster.rs`) gives every position replica the position
//! it returns, so no replica reads a fragment's position past it.
//!
//! `quad_shade`, `shadow_shade`, `glyph_position_shade` and `color_glyph_position_shade` are the
//! lines of those fragment stages after the clip test, which is the only discard they have: the
//! clamped routing of stage 1 (`clamped.rs`) runs them with no test, and the `fs_main`
//! replicas run the test and then the same function. Those lines are also the `fs_main` of the
//! clamped shaders (`shaders/*_clamped.wgsl`). `snap_clip_wgsl` copies the `snap_clip` of
//! `shaders/clamp.wgsl`, which those shaders include; their vertex stage is modelled by `clamped.rs`, through `clip::snap_clip`.
//!
//! `opaque_vs_main` and `opaque_fs_main` copy the two stages of `shaders/opaque.wgsl` (stage 2's
//! flat rectangle); `to_clip` of `common.wgsl` is inline in the first. The opaque path's reference
//! (`ordered.rs`) calls them. Only tests call `sequence_z` and the `*_depth_z` functions, which copy the depth that pass B's six variants
//! (`shaders/*_depth.wgsl`) add to their bases' vertex stages; the x and y are the bases'.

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

/// Which `surface_px` a pass's shaders hold: how a fragment's position on the target becomes its
/// position on the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SurfacePx {
    /// `surface_px` of common.wgsl: the target is the surface.
    MainPass,
    /// `surface_px` of the backdrop variants: the target is a page, whose corner lies at this position on
    /// the surface (the push block's `surface_origin`).
    #[cfg(any(test, feature = "glass"))]
    Page([f32; 2]),
}

impl SurfacePx {
    /// `surface_px` at `position`, a fragment's position on the target. In the main pass it is the
    /// position itself, bit for bit.
    pub(crate) fn of(self, position: [f32; 2]) -> [f32; 2] {
        match self {
            SurfacePx::MainPass => position,
            #[cfg(any(test, feature = "glass"))]
            SurfacePx::Page(origin) => [0, 1].map(|axis| position[axis] + origin[axis]),
        }
    }

    /// The surface position of the target's corner, from which the rasteriser finds a surface rectangle
    /// on the target, as `to_clip` places it.
    pub(super) fn origin(self) -> [f64; 2] {
        match self {
            SurfacePx::MainPass => [0.0; 2],
            #[cfg(any(test, feature = "glass"))]
            SurfacePx::Page(origin) => origin.map(f64::from),
        }
    }
}

/// `outside_clip` of common.wgsl: whether the pixel centre `position` lies outside `clip`
/// (x, y, w, h), whose left and top edges are inside.
pub(crate) fn outside_clip(position: [f32; 2], clip: [f32; 4]) -> bool {
    position[0] < clip[0]
        || position[1] < clip[1]
        || position[0] >= clip[0] + clip[2]
        || position[1] >= clip[1] + clip[3]
}

/// `snap_clip` of `shaders/clamp.wgsl` (the clamped shaders' vertex stages call it), step for step: the pixel
/// rectangle `(x, y, w, h)`, each a whole number in `f32`, that `outside_clip` keeps for `clip`
/// inside the surface `viewport` (the push constant), and all zeros when it keeps no pixel. The
/// Rust twin is `clip::snap_clip`, which this is tested against (`tests/clamp.rs`).
#[cfg(test)]
pub(crate) fn snap_clip_wgsl(clip: [f32; 4], viewport: [f32; 2]) -> [f32; 4] {
    // `ceil(edge - 0.5)` held in `0..=surface`: the first pixel whose centre is not before it.
    let first_kept = |edge: f32, limit: f32| clamp_wgsl((edge - 0.5).ceil(), 0.0, limit);
    let first = [0, 1].map(|a| first_kept(clip[a], viewport[a]));
    // The right and bottom edges are the sum rounded to `f32` first, as `outside_clip` does.
    let past = [0, 1].map(|a| first_kept(clip[a] + clip[a + 2], viewport[a]));
    let size = [0, 1].map(|a| (past[a] - first[a]).max(0.0));
    if size[0] == 0.0 || size[1] == 0.0 {
        return [0.0; 4];
    }
    [first[0], first[1], size[0], size[1]]
}

/// What quad.wgsl's `vs_main` hands its fragments, but `local`: `centre` gives it per pixel.
pub(crate) struct QuadVarying {
    centre: [f32; 2],
    half_size: [f32; 2],
    radii: [f32; 4],
    fill: [f32; 4],
    border: [f32; 4],
    border_width: f32,
    clip: [f32; 4],
}

/// `vs_main` of quad.wgsl, for the flat outputs. Its `local`, `(corner - 0.5) * size` at the
/// corner `corner`, is `position - (origin + half_size)` at a position inside the quad.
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

/// `corner_radius` of rounded_rect.wgsl: radii are top-left, top-right, bottom-right, bottom-left.
pub(crate) fn corner_radius(p: [f32; 2], radii: [f32; 4]) -> f32 {
    // `select(f, t, cond)` is `t` when `cond` holds.
    if p[1] < 0.0 {
        return if p[0] < 0.0 { radii[0] } else { radii[1] };
    }
    if p[0] < 0.0 { radii[3] } else { radii[2] }
}

/// `rounded_rect_distance` of rounded_rect.wgsl: the signed distance to a rounded rectangle centred
/// on the origin, negative inside.
pub(crate) fn rounded_rect_distance(p: [f32; 2], half_size: [f32; 2], radius: f32) -> f32 {
    let r = radius.min(half_size[0].min(half_size[1]));
    let q = [p[0].abs() - half_size[0] + r, p[1].abs() - half_size[1] + r];
    let (mx, my) = (q[0].max(0.0), q[1].max(0.0));
    (mx * mx + my * my).sqrt() + q[0].max(q[1]).min(0.0) - r
}

impl QuadVarying {
    /// `local` as quad_position.wgsl's `fs_main` computes it: the pixel centre less the
    /// rectangle's centre.
    pub(crate) fn position_local(&self, position: [f32; 2]) -> [f32; 2] {
        [position[0] - self.centre[0], position[1] - self.centre[1]]
    }
}

/// `fs_main` of quad_position.wgsl at the pixel centre `position`: the premultiplied colour it
/// returns, or `None` where it discards.
pub(crate) fn quad_fs_main(v: &QuadVarying, position: [f32; 2]) -> Option<[f32; 4]> {
    quad_fs_main_at(v, position, v.position_local(position))
}

/// `fs_main` of quad.wgsl at the pixel centre `position` with the `local` the vertex stage
/// interpolated to it (quad_position.wgsl's `fs_main` runs the same lines after computing
/// `local`): the premultiplied colour it returns, or `None` where it discards.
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

/// The lines of `fs_main` of quad.wgsl after its clip test, which are all the discards it has:
/// the premultiplied colour at `local`. The clamped routing runs these with no clip test.
pub(crate) fn quad_shade(v: &QuadVarying, local: [f32; 2]) -> [f32; 4] {
    let d = rounded_rect_distance(local, v.half_size, corner_radius(local, v.radii));
    let outer = (0.5 - d).clamp(0.0, 1.0);
    let inner = (0.5 - (d + v.border_width)).clamp(0.0, 1.0);
    [0, 1, 2, 3].map(|c| v.fill[c] * inner + v.border[c] * (outer - inner))
}

/// What glyph.wgsl's `vs_main` hands its fragments, but `uv`, which the rasteriser interpolates
/// from the corners' [`Self::corner_uv`].
pub(crate) struct GlyphVarying {
    uv: [f32; 4],
    atlas_size: f32,
    color: [f32; 4],
    clip: [f32; 4],
    scaled: bool,
}

/// `vs_main` of glyph.wgsl, for the flat outputs; `atlas_size` is the push constant, the
/// atlas's side.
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
    /// Whether the fragment stage samples with the linear sampler: the flat `scaled` output of
    /// `vs_main`.
    #[cfg(test)]
    pub(crate) fn is_scaled(&self) -> bool {
        self.scaled
    }

    /// The `uv` `vs_main` writes at the strip corner `corner` (`unit_corner`'s): the source
    /// rectangle's corner over the atlas side.
    pub(crate) fn corner_uv(&self, corner: [f32; 2]) -> [f32; 2] {
        corner_uv(self.uv, self.atlas_size, corner)
    }
}

/// `(glyph.uv.xy + corner * glyph.uv.zw) / pc.atlas_size` of both glyph kinds' `vs_main`.
fn corner_uv(source: [f32; 4], atlas_size: f32, corner: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|i| (source[i] + corner[i] * source[i + 2]) / atlas_size)
}

/// The texel the nearest-texel, clamp-to-edge sampler reads for the normalised coordinates
/// `uv` of an atlas `atlas_size` texels wide: texel `floor(uv * side)`, clamped to the atlas.
/// Shared by both glyph kinds and both routings.
fn texel_at(uv: [f32; 2], atlas_size: f32) -> [u32; 2] {
    let last = atlas_size - 1.0;
    uv.map(|u| (u * atlas_size).floor().clamp(0.0, last) as u32)
}

/// `scaled` of the glyph kinds' `vs_main`, `any(glyph.bounds.zw != glyph.uv.zw)`: whether the
/// quad's size differs from its source rectangle's, in px and texels. It is derived from the raw
/// instance, never from the normalised `uv`, so a glyph drawn 1:1 (equal sizes, which is what
/// the scene's unscaled glyphs are) is false and keeps the nearest-texel sampler.
fn is_scaled(bounds: [f32; 4], uv: [f32; 4]) -> bool {
    bounds[2] != uv[2] || bounds[3] != uv[3]
}

/// What the atlas sampler of a glyph reads at the normalised coordinates `uv`: the four
/// channels of the texel [`texel_at`] picks when `linear` is false, and when it is true the
/// bilinear blend of the four texels around the point `uv * side - 0.5` (clamp to edge), as
/// the linear, clamp-to-edge sampler of the scaled glyphs does. `fetch` gives the channels of
/// texel `(x, y)` already decoded (the colour atlas's sRGB to linear: the format decodes before
/// it filters). The replica blends in `f32`; a GPU's fixed-point weights may differ in the last
/// bit.
fn sample_atlas(
    uv: [f32; 2],
    atlas_size: f32,
    linear: bool,
    fetch: impl Fn(u32, u32) -> [f32; 4],
) -> [f32; 4] {
    if !linear {
        let texel = texel_at(uv, atlas_size);
        return fetch(texel[0], texel[1]);
    }
    let last = atlas_size - 1.0;
    let at = uv.map(|u| u * atlas_size - 0.5);
    let base = at.map(f32::floor);
    let weight = [at[0] - base[0], at[1] - base[1]];
    let texel = |dx: f32, dy: f32| {
        let x = (base[0] + dx).clamp(0.0, last) as u32;
        let y = (base[1] + dy).clamp(0.0, last) as u32;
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

/// The coverage a grey glyph's sampler reads at `uv` ([`sample_atlas`]).
fn grey_coverage(atlas: &ReferenceAtlas, uv: [f32; 2], atlas_size: f32, linear: bool) -> f32 {
    let channels = |x, y| [f32::from(atlas.texel(x, y)[0]) / 255.0, 0.0, 0.0, 0.0];
    sample_atlas(uv, atlas_size, linear, channels)[0]
}

/// The straight, linear-light texel a colour glyph's sampler reads at `uv` ([`sample_atlas`]).
fn colour_texel(atlas: &ReferenceAtlas, uv: [f32; 2], atlas_size: f32, linear: bool) -> [f32; 4] {
    let tables = srgb();
    let channels = |x, y| {
        let bytes = atlas.texel(x, y);
        let rgb = [0, 1, 2].map(|c| tables.decode(bytes[c]));
        [rgb[0], rgb[1], rgb[2], f32::from(bytes[3]) / 255.0]
    };
    sample_atlas(uv, atlas_size, linear, channels)
}

/// `fs_main` of glyph.wgsl at the pixel centre `position` with the `uv` the vertex stage
/// interpolated to it, sampling `atlas` (which has a texture) with the sampler the glyph's
/// flag picks: the nearest-texel, clamp-to-edge one, or the linear one when it is scaled.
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

/// What glyph_position.wgsl's `vs_main` hands its fragments: the glyph's bounds and its source
/// rectangle over the atlas side, flat.
pub(crate) struct GlyphPositionVarying {
    bounds: [f32; 4],
    uv_rect: [f32; 4],
    atlas_size: f32,
    color: [f32; 4],
    clip: [f32; 4],
    scaled: bool,
}

/// `vs_main` of glyph_position.wgsl, for the flat outputs; `atlas_size` is the push constant,
/// the atlas's side.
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

/// `uv` as the `fs_main` of the glyph position variants computes it from the pixel centre,
/// the glyph's bounds and its source rectangle over the atlas side.
fn position_uv(bounds: [f32; 4], uv_rect: [f32; 4], position: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|i| uv_rect[i] + (position[i] - bounds[i]) / bounds[i + 2] * uv_rect[i + 2])
}

impl GlyphPositionVarying {
    /// Whether the fragment stage samples with the linear sampler: the flat `scaled` output of
    /// `vs_main`.
    #[cfg(test)]
    pub(crate) fn is_scaled(&self) -> bool {
        self.scaled
    }

    /// The normalised atlas coordinates of the pixel centre `position`.
    pub(crate) fn uv_at(&self, position: [f32; 2]) -> [f32; 2] {
        position_uv(self.bounds, self.uv_rect, position)
    }
}

/// `fs_main` of glyph_position.wgsl at the pixel centre `position`, sampling `atlas` (which has
/// a texture) as the nearest-texel, clamp-to-edge sampler does.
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

/// The lines of `fs_main` of glyph_position.wgsl after its clip test: the premultiplied colour
/// at `position`. The clamped routing runs these with no clip test.
pub(crate) fn glyph_position_shade(
    v: &GlyphPositionVarying,
    position: [f32; 2],
    atlas: &ReferenceAtlas,
) -> [f32; 4] {
    let coverage = grey_coverage(atlas, v.uv_at(position), v.atlas_size, v.scaled);
    v.color.map(|c| c * coverage)
}

/// What color_glyph.wgsl's `vs_main` hands its fragments, but `uv`, which the rasteriser
/// interpolates from the corners' [`Self::corner_uv`].
pub(crate) struct ColorGlyphVarying {
    uv: [f32; 4],
    atlas_size: f32,
    clip: [f32; 4],
    opacity: f32,
    scaled: bool,
    color_factor: f32,
}

/// `vs_main` of color_glyph.wgsl, for the flat outputs; `atlas_size` is the push constant, the
/// colour atlas's side.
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
    /// Whether the fragment stage samples with the linear sampler: the flat `scaled` output of
    /// `vs_main`.
    #[cfg(test)]
    pub(crate) fn is_scaled(&self) -> bool {
        self.scaled
    }

    /// The `uv` `vs_main` writes at the strip corner `corner` (`unit_corner`'s).
    pub(crate) fn corner_uv(&self, corner: [f32; 2]) -> [f32; 2] {
        corner_uv(self.uv, self.atlas_size, corner)
    }
}

/// The premultiplied colour of the colour atlas texel `texel` (straight, linear light: the
/// sampler decodes sRGB and leaves the alpha linear) at `opacity`, as the fragment stage
/// premultiplies and scales it: red, green and blue by the alpha and the darken `factor`, then
/// all four by the opacity. The replica decodes by the table of `blend.rs`, which a GPU's
/// own decode may differ from by the format's tolerance. A filtered texel is blended straight,
/// so a scaled colour glyph's edge, where a transparent black texel is one of the four, comes
/// out darker than a premultiplied blend would.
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

/// `fs_main` of color_glyph.wgsl at the pixel centre `position` with the `uv` the vertex stage
/// interpolated to it, sampling `atlas` (which has a texture).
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

/// What color_glyph_position.wgsl's `vs_main` hands its fragments: the glyph's bounds and its
/// source rectangle over the atlas side, flat.
pub(crate) struct ColorGlyphPositionVarying {
    bounds: [f32; 4],
    uv_rect: [f32; 4],
    atlas_size: f32,
    clip: [f32; 4],
    opacity: f32,
    scaled: bool,
    color_factor: f32,
}

/// `vs_main` of color_glyph_position.wgsl, for the flat outputs; `atlas_size` is the push
/// constant, the colour atlas's side.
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
    /// Whether the fragment stage samples with the linear sampler: the flat `scaled` output of
    /// `vs_main`.
    #[cfg(test)]
    pub(crate) fn is_scaled(&self) -> bool {
        self.scaled
    }

    /// The normalised atlas coordinates of the pixel centre `position`.
    pub(crate) fn uv_at(&self, position: [f32; 2]) -> [f32; 2] {
        position_uv(self.bounds, self.uv_rect, position)
    }
}

/// `fs_main` of color_glyph_position.wgsl at the pixel centre `position`, sampling `atlas`
/// (which has a texture).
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

/// The lines of `fs_main` of color_glyph_position.wgsl after its clip test: the premultiplied
/// colour at `position`. The clamped routing runs these with no clip test.
pub(crate) fn color_glyph_position_shade(
    v: &ColorGlyphPositionVarying,
    position: [f32; 2],
    atlas: &ReferenceAtlas,
) -> [f32; 4] {
    let texel = colour_texel(atlas, v.uv_at(position), v.atlas_size, v.scaled);
    color_glyph_color(texel, v.opacity, v.color_factor)
}

/// The quad shadow.wgsl's `vs_main` draws, as `(origin, size)` in a [`Rect`]: the bounds grown
/// by 3 sigma, and a negative blur grows them by nothing.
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

/// What shadow.wgsl's `vs_main` hands its fragments, but `local`: `centre` gives it per pixel.
pub(crate) struct ShadowVarying {
    centre: [f32; 2],
    half_size: [f32; 2],
    color: [f32; 4],
    radius: f32,
    sigma: f32,
    clip: [f32; 4],
}

/// `vs_main` of shadow.wgsl, for the flat outputs. Its `local`, the pixel less the unblurred
/// rectangle's centre, is `position - centre` at a position inside the quad
/// ([`shadow_vs_main`] is the quad).
pub(crate) fn shadow_flat_outputs(shadow: &ShadowInstance) -> ShadowVarying {
    // Keeps the maths finite for blur = 0, which then draws a hard-edged rect.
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

/// `gaussian` of shadow.wgsl.
fn gaussian(x: f32, sigma: f32) -> f32 {
    // The shader's `PI`, 3.141592653589793, as an f32.
    use std::f32::consts::PI;
    (-(x * x) / (2.0 * sigma * sigma)).exp() / ((2.0 * PI).sqrt() * sigma)
}

/// WGSL's `sign`: 1, -1, or 0 at 0 (Rust's `signum` gives 1 at 0).
fn sign(v: f32) -> f32 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// `erf2` of shadow.wgsl: the Abramowitz and Stegun approximation of erf, two values at once.
fn erf2(v: [f32; 2]) -> [f32; 2] {
    v.map(|v| {
        let s = sign(v);
        let a = v.abs();
        let mut x = 1.0 + (0.278393 + (0.230389 + 0.000972 * a + 0.078108 * a * a) * a) * a;
        x *= x;
        s - s / (x * x)
    })
}

/// `shadow_x` of shadow.wgsl: the blurred coverage along x of the row at height `y`.
fn shadow_x(x: f32, y: f32, sigma: f32, radius: f32, half_size: [f32; 2]) -> f32 {
    let delta = (half_size[1] - radius - y.abs()).min(0.0);
    let curved = half_size[0] - radius + 0.0f32.max(radius * radius - delta * delta).sqrt();
    let scale = 0.5f32.sqrt() / sigma;
    let integral = erf2([(x - curved) * scale, (x + curved) * scale]).map(|e| 0.5 + 0.5 * e);
    integral[1] - integral[0]
}

/// WGSL's `clamp(e, low, high)` as `min(max(e, low), high)`, which is what it gives for
/// `low <= high`. For `low > high` WGSL and SPIR-V's `FClamp` leave the result undefined and a
/// GPU may return the median; this gives `high`, so the reference is not claimed equal to a GPU
/// there. A shadow of negative height reaches that case (the scene keeps it when its blur makes
/// the extent positive), and Rust's `f32::clamp` would panic on it.
fn clamp_wgsl(e: f32, low: f32, high: f32) -> f32 {
    e.max(low).min(high)
}

impl ShadowVarying {
    /// `local` as shadow_position.wgsl's `fs_main` computes it: the pixel centre less the
    /// unblurred rectangle's centre.
    pub(crate) fn position_local(&self, position: [f32; 2]) -> [f32; 2] {
        [position[0] - self.centre[0], position[1] - self.centre[1]]
    }
}

/// `fs_main` of shadow_position.wgsl at the pixel centre `position`: the premultiplied colour it
/// returns, or `None` where it discards.
pub(crate) fn shadow_fs_main(v: &ShadowVarying, position: [f32; 2]) -> Option<[f32; 4]> {
    shadow_fs_main_at(v, position, v.position_local(position))
}

/// `fs_main` of shadow.wgsl at the pixel centre `position` with the `local` the vertex stage
/// interpolated to it (shadow_position.wgsl's `fs_main` runs the same lines after computing
/// `local`): the premultiplied colour it returns, or `None` where it discards. The Gaussian is
/// sampled down the column at four points and integrated exactly along the row.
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

/// The lines of `fs_main` of shadow.wgsl after its clip test: the premultiplied colour at the
/// `local` position `p`. The clamped routing runs these with no clip test.
pub(crate) fn shadow_shade(v: &ShadowVarying, p: [f32; 2]) -> [f32; 4] {
    let alpha = shadow_alpha(p, v.sigma, v.radius, v.half_size);
    v.color.map(|c| c * alpha)
}

/// `blurred_rect` of shadow.wgsl: the blurred coverage of the plain rectangle, the exact blur
/// along each axis multiplied.
fn blurred_rect(p: [f32; 2], sigma: f32, half_size: [f32; 2]) -> f32 {
    let scale = 0.5f32.sqrt() / sigma;
    let along = |x: f32, half: f32| {
        let [low, high] = erf2([(x - half) * scale, (x + half) * scale]);
        high - low
    };
    0.25 * along(p[0], half_size[0]) * along(p[1], half_size[1])
}

/// `on_straight_edge` of shadow.wgsl: whether `p` is farther than `radius + 3 sigma` from the
/// rounded corners along an edge, in either direction.
fn on_straight_edge(p: [f32; 2], sigma: f32, radius: f32, half_size: [f32; 2]) -> bool {
    let reach = [
        half_size[0] - (radius + 3.0 * sigma),
        half_size[1] - (radius + 3.0 * sigma),
    ];
    radius >= 0.0 && (p[0].abs() <= reach[0] || p[1].abs() <= reach[1])
}

/// `shadow_alpha` of shadow.wgsl: the closed form along a straight edge, the four samples in a
/// corner zone.
fn shadow_alpha(p: [f32; 2], sigma: f32, radius: f32, half_size: [f32; 2]) -> f32 {
    if on_straight_edge(p, sigma, radius, half_size) {
        blurred_rect(p, sigma, half_size)
    } else {
        four_samples(p, sigma, radius, half_size)
    }
}

/// `four_samples` of shadow.wgsl: the blurred coverage at `p`, with the Gaussian sampled down
/// the column at four points and the blur along the row exact.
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

// ---- line.wgsl, replicated on the CPU ------------------------------------------------
//
// `line_vertex` copies `vs_main` of `shaders/line.wgsl` and `line_coverage` its `fs_main` with
// `segment_distance`, step for step; keep them in sync with it.

/// `unit_corner` of common.wgsl.
pub(crate) fn unit_corner(vertex_index: u32) -> [f32; 2] {
    [(vertex_index & 1) as f32, ((vertex_index >> 1) & 1) as f32]
}

/// The pixel position `vs_main` puts triangle-strip vertex `vertex_index` at.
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

/// The coverage `fs_main` gives the pixel whose centre is `p` (alpha of the output over
/// the colour's alpha).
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

/// `fs_main` of line.wgsl at the pixel centre `position`: the premultiplied colour it returns,
/// or `None` where it discards.
pub(crate) fn line_fs_main(l: &LineInstance, position: [f32; 2]) -> Option<[f32; 4]> {
    if outside_clip(position, l.clip) {
        return None;
    }
    Some(line_shade(l, position))
}

/// The lines of `fs_main` of line.wgsl after its clip test, which `fs_main` of
/// line_clamped.wgsl is alone: the premultiplied colour at the pixel centre `position`. The
/// clamped routing runs this with no clip test for a line inside its clip.
pub(crate) fn line_shade(l: &LineInstance, position: [f32; 2]) -> [f32; 4] {
    let coverage = line_coverage(l, position);
    l.color.map(|c| c * coverage)
}

/// Whether the pixel centre `p` lies in the rotated rectangle `vs_main` draws for the line: the
/// pixels a rasteriser gives the line's fragment stage. The bounding box holds more, which
/// have coverage 0 and no fragment on a GPU.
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

/// The smallest and largest of `values`.
fn min_max(values: [f32; 4]) -> (f32, f32) {
    values
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        })
}

/// The rectangle that bounds the four vertices `vs_main` puts a line's quad at, in px.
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

// ---- The opaque shader (opaque.wgsl) --------------------------------------------------------

/// What opaque.wgsl's `vs_main` hands the rasteriser and its fragments: the clip-space position
/// with the depth of the instance's number, and the flat fill.
pub(crate) struct OpaqueVarying {
    pub(crate) position: [f32; 4],
    pub(crate) fill: [f32; 4],
}

/// `vs_main` of opaque.wgsl at triangle-strip vertex `vertex_index`, for a surface of `viewport`
/// px (the push constant). `to_clip` of common.wgsl is inline: `pixel / viewport * 2 - 1`, with
/// the depth written in place of its 0.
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

/// `fs_main` of opaque.wgsl: the fill as it is. The shader has no clip test and no coverage, so
/// there is nothing to discard and nothing to blend.
pub(crate) fn opaque_fs_main(v: &OpaqueVarying) -> [f32; 4] {
    v.fill
}

// ---- The depth variants of pass B (depth.wgsl and the six `*_depth.wgsl`) ----------------------

/// `sequence_z` of depth.wgsl: the clip-space depth of paint-order number `sequence`, in the
/// same order of operations as `opaque_vs_main`'s.
#[cfg(test)]
pub(crate) fn sequence_z(sequence: u32) -> f32 {
    1.0 - 2.0 * sequence as f32 / 65535.0
}

/// The depth the vertex stage of `quad_depth.wgsl` writes: `sequence_z` of the instance's
/// number. Its x and y are those of `quad_clamped.wgsl`.
#[cfg(test)]
pub(crate) fn quad_depth_z(quad: &QuadInstance) -> f32 {
    sequence_z(quad.sequence)
}

/// The depth `shadow_depth.wgsl` writes.
#[cfg(test)]
pub(crate) fn shadow_depth_z(shadow: &ShadowInstance) -> f32 {
    sequence_z(shadow.sequence)
}

/// The depth `line_clamped_depth.wgsl` and `line_depth.wgsl` write: the same for both.
#[cfg(test)]
pub(crate) fn line_depth_z(line: &LineInstance) -> f32 {
    sequence_z(line.sequence)
}

/// The depth `color_glyph_depth.wgsl` writes.
#[cfg(test)]
pub(crate) fn color_glyph_depth_z(glyph: &ColorGlyphInstance) -> f32 {
    sequence_z(glyph.sequence)
}

/// The depth `glyph_depth.wgsl` writes: a grey glyph has no number of its own, so every glyph of
/// a batch takes the batch's `sequence_base` from the push constants.
#[cfg(test)]
pub(crate) fn glyph_depth_z(sequence_base: u32) -> f32 {
    sequence_z(sequence_base)
}

// ---- Pictures ---------------------------------------------------------------------------------
//
// The maths the picture shaders (`shaders/picture*.wgsl`) copy, named for the stages and files
// they describe; the snapshot test in `src/shaders/pictures/tests.rs` fails when the shaders change.

/// What the picture shaders' `vs_main` hands its fragments, flat: the picture's rectangle, its
/// corner radii and source rectangle, the texture's size (the push constant `atlas_size`), the
/// clip, the fade and darken, whether it is drawn scaled, and the colour form its pipeline has.
/// `local` and the texel position come per pixel: computed from the position, or interpolated
/// from [`Self::corner_local`] and [`Self::corner_texel`].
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

/// `vs_main` of the picture shaders, for the flat outputs: `size` is the slot texture's width and
/// height in texels, `form` the colour form of the pipeline. A picture is drawn scaled, and
/// sampled bilinearly, when its rectangle's size differs from its source rectangle's, as a
/// glyph is (`any(bounds.zw != uv.zw)`).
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
    /// `local` as the position variant computes it: the pixel centre less the rectangle's centre,
    /// as `quad_position.wgsl` computes it.
    pub(crate) fn position_local(&self, position: [f32; 2]) -> [f32; 2] {
        [position[0] - self.centre[0], position[1] - self.centre[1]]
    }

    /// The texel position the position variant computes for the pixel centre `position`: the
    /// position's share of the rectangle, carried into the source rectangle, in texels.
    pub(crate) fn position_texel(&self, position: [f32; 2]) -> [f32; 2] {
        let (b, uv) = (self.bounds, self.uv);
        [0, 1].map(|i| uv[i] + (position[i] - b[i]) / b[i + 2] * uv[i + 2])
    }

    /// The `local` the interpolating `vs_main` writes at the strip corner `corner`:
    /// `(corner - 0.5) * bounds.zw`, as quad.wgsl's.
    pub(crate) fn corner_local(&self, corner: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| (corner[i] - 0.5) * self.bounds[i + 2])
    }

    /// The texel position the interpolating `vs_main` writes at the strip corner `corner`:
    /// `uv.xy + corner * uv.zw`, in texels, not normalised, so the fragment stage clamps it to the
    /// source rectangle in texels.
    pub(crate) fn corner_texel(&self, corner: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| self.uv[i] + corner[i] * self.uv[i + 2])
    }
}

/// `fs_main` of `picture_position.wgsl` at the pixel centre `position`, sampling `texture`: the
/// premultiplied colour it returns, or `None` where it discards.
pub(crate) fn picture_fs_main(
    v: &PictureVarying,
    position: [f32; 2],
    texture: &PictureTexture,
) -> Option<[f32; 4]> {
    let (local, texel) = (v.position_local(position), v.position_texel(position));
    picture_fs_main_at(v, position, local, texel, texture)
}

/// `fs_main` of `picture.wgsl` at the pixel centre `position`, with the `local` and the texel
/// position the vertex stage interpolated to it (the position variant runs the same lines after
/// computing them).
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

/// The lines of the picture shaders' `fs_main` after the clip test, which is the only discard
/// they have: the rounded coverage at `local`, the texel position held inside the source
/// rectangle, the sample in the pipeline's colour form, then the darken on red, green and blue
/// and the fade and coverage on all four. The clamped routing runs these with no clip test.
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

/// The coverage of a rounded rectangle at `local`, as quad.wgsl's fill without a border has it:
/// the distance field of `rounded_rect.wgsl` through a one-pixel ramp.
fn rounded_coverage(local: [f32; 2], half_size: [f32; 2], radii: [f32; 4]) -> f32 {
    let d = rounded_rect_distance(local, half_size, corner_radius(local, radii));
    (0.5 - d).clamp(0.0, 1.0)
}

/// `texel` held inside the source rectangle `uv` inset by half a texel on each side, so that a
/// bilinear sample reads only texels of the source rectangle (with weight zero for one past its
/// edge when the edge is a whole texel). A side under one texel is inset by half its own length,
/// to its middle. `min(max(..))`, not WGSL's `clamp`, which is undefined when the low bound passes
/// the high one, as rounding can make it here.
fn inset_texel(texel: [f32; 2], uv: [f32; 4]) -> [f32; 2] {
    [0, 1].map(|i| {
        let inset = (uv[i + 2] * 0.5).min(0.5);
        clamp_wgsl(texel[i], uv[i] + inset, uv[i] + uv[i + 2] - inset)
    })
}

/// What the sampler of a picture texture of `size` texels reads at the normalised coordinates
/// `uv`: the texel `floor(uv * size)` clamped to the texture with the nearest sampler, and with
/// the linear one the bilinear blend of the four texels around `uv * size - 0.5`, clamped to
/// the texture (clamp to edge). `fetch` gives a texel's channels as the format hands them to the
/// filter. [`sample_atlas`] is the same for a square atlas.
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

/// The premultiplied, linear colour a picture's pipeline reads from `texture` at the normalised
/// coordinates `uv`, in its colour form:
///
/// - Form U (`R8G8B8A8_UNORM`): the sampler filters the premultiplied encoded bytes as they are;
///   the shader divides red, green and blue by the alpha (held to 1 at most, so bytes above
///   their alpha read as full), decodes each with `srgb_to_linear`, the formula the decode table
///   of `blend.rs` is made with (equal to the table at every byte, which is what a texel of
///   alpha 255 read 1:1 gives), and multiplies by the alpha again; alpha 0 is transparent black.
///   Filtering premultiplied values keeps a transparent texel from darkening its neighbour.
/// - Form S (`R8G8B8A8_SRGB`): the sampler decodes each texel's red, green and blue bytes by the
///   table before it filters, the alpha linear, and the shader takes the result as it is. The
///   format decodes premultiplied encoded channels, so a texel of partial alpha reads darker
///   than form U reads it; an opaque or transparent texel read 1:1 reads the same.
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

/// Form U's decode of a filtered texel `s` of premultiplied encoded channels: the straight
/// encoded colour (`s.rgb / s.a`, at most 1), decoded, premultiplied again; alpha 0 gives
/// transparent black.
fn unpremultiplied_decode(s: [f32; 4]) -> [f32; 4] {
    let alpha = s[3];
    if alpha <= 0.0 {
        return [0.0; 4];
    }
    let rgb = [0, 1, 2].map(|c| srgb_to_linear((s[c] / alpha).min(1.0)) * alpha);
    [rgb[0], rgb[1], rgb[2], alpha]
}
