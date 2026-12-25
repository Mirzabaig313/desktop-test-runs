//! The two routings of the coordinates a fragment shader reads, for stage 0b.
//!
//! [`Coordinates::Position`] is what the position variants (`shaders/*_position.wgsl`) do: the
//! fragment stage computes `local` or `uv` from the pixel centre. [`Coordinates::Interpolated`]
//! is what today's shaders do: the vertex stage writes the value at each corner of the quad's
//! triangle strip and the rasteriser interpolates it to the pixel. This file models that second
//! routing in `f32`: the corners' positions go through `to_clip` and back through the viewport
//! transform, are snapped to the sub-pixel grid ([`SUBPIXEL_STEPS_PER_PX`]), and the value is the
//! barycentric sum over the triangle the pixel lies in, the corners' values staying unsnapped.
//!
//! The snap is an assumption, not a measurement: a rasteriser snaps its vertex positions to a
//! fixed-point grid (the Vulkan minimum is 4 bits, 8 is common), and whether a GPU then
//! interpolates from the snapped or the unsnapped positions is not confirmed. The model takes the
//! snapped ones, which gives the larger difference from the position routing. Without the snap
//! the two routings differ by `f32` rounding only, which changed no pixel of the bound's scenes.
//! What the model does not cover, and the device readback measures instead: the GPU's own
//! order of operations and precision. A scene that passes the bound here is not a claim about
//! a GPU.

use super::pictures::PictureTexture;
use super::raster::for_each_covered;
use super::shaders::{PictureVarying, picture_fs_main_at};
use super::shaders::{
    color_glyph_fs_main, color_glyph_vs_main, glyph_fs_main, glyph_vs_main, quad_fs_main_at,
    quad_vs_main, shadow_flat_outputs, shadow_fs_main_at, shadow_vs_main,
};
use super::target::Target;
use super::{ReferenceAtlas, rect_of};
use crate::geometry::Rect;
use crate::instances::{ColorGlyphInstance, GlyphInstance, QuadInstance, ShadowInstance};

/// How a render gets the coordinates the four kinds with a position variant read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Coordinates {
    /// Computed in the fragment stage from the pixel centre: the position variants, stage 0b.
    Position,
    /// Written at the quad's corners by the vertex stage and interpolated: today's shaders.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only tests render the interpolated routing")
    )]
    Interpolated,
}

/// The rasteriser's sub-pixel grid in steps to a pixel (8 bits). Vertex positions are rounded to
/// a multiple of 1/256 px; the Vulkan specification's minimum is 16 steps, and many devices use
/// 256. The device's own value is `subPixelPrecisionBits` of its limits.
const SUBPIXEL_STEPS_PER_PX: f32 = 256.0;

/// The corners of a triangle strip's quad, as `unit_corner` gives them for vertices 0 to 3.
const STRIP_CORNERS: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];

/// The strip's two triangles as indices into its four vertices: Vulkan draws vertices
/// (0, 1, 2) and then (1, 3, 2), which keeps the winding.
const STRIP_TRIANGLES: [[usize; 3]; 2] = [[0, 1, 2], [1, 3, 2]];

/// The position the rasteriser sees for the vertex at framebuffer pixel `pixel`: `to_clip`
/// maps it to clip space in the vertex shader, the viewport transform maps it back, each in
/// `f32`, and the result is snapped to the sub-pixel grid.
fn rasteriser_position(pixel: [f32; 2], viewport: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|i| {
        let clip = pixel[i] / viewport[i] * 2.0 - 1.0;
        let framebuffer = viewport[i] * 0.5 * clip + viewport[i] * 0.5;
        (framebuffer * SUBPIXEL_STEPS_PER_PX).round() / SUBPIXEL_STEPS_PER_PX
    })
}

fn cross(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

fn minus(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

/// The barycentric weights of `p` in the triangle `a`, `b`, `c`, in `f32`.
fn barycentric(a: [f32; 2], b: [f32; 2], c: [f32; 2], p: [f32; 2]) -> [f32; 3] {
    let area = cross(minus(b, a), minus(c, a));
    let l1 = cross(minus(p, a), minus(c, a)) / area;
    let l2 = cross(minus(b, a), minus(p, a)) / area;
    [1.0 - l1 - l2, l1, l2]
}

/// The value at the pixel centre `p` of a varying that has `values[i]` at the strip vertex `i`
/// of the quad whose vertices the rasteriser sees at `positions`: the barycentric sum over the
/// first triangle that holds `p`, or over the second one when none does (a pixel centre on the
/// shared edge that rounding puts just outside both).
pub(crate) fn interpolate_strip(
    positions: &[[f32; 2]; 4],
    values: &[[f32; 2]; 4],
    p: [f32; 2],
) -> [f32; 2] {
    let mut sum = [0.0; 2];
    for (n, [i, j, k]) in STRIP_TRIANGLES.into_iter().enumerate() {
        let weights = barycentric(positions[i], positions[j], positions[k], p);
        let inside = weights.iter().all(|w| *w >= 0.0);
        if inside || n == STRIP_TRIANGLES.len() - 1 {
            for c in 0..2 {
                sum[c] = weights[0] * values[i][c]
                    + weights[1] * values[j][c]
                    + weights[2] * values[k][c];
            }
            break;
        }
    }
    sum
}

/// The pixel of strip corner `corner` of the quad `rect`, as `vs_main` computes it
/// (`origin + corner * size`).
fn corner_pixel(rect: Rect, corner: [f32; 2]) -> [f32; 2] {
    [rect.x + corner[0] * rect.w, rect.y + corner[1] * rect.h]
}

/// Draws the quad `rect` the way a rasteriser interpolates: each covered pixel centre gets the
/// value `values` (one per strip corner) interpolates to, and `shade` turns it into a colour.
/// `may_hide` is true for a quad (see [`Target::write`]).
fn draw_strip(
    target: &mut Target,
    rect: Rect,
    values: [[f32; 2]; 4],
    may_hide: bool,
    mut shade: impl FnMut([f32; 2], [f32; 2]) -> Option<[f32; 4]>,
) {
    let viewport = [target.width() as f32, target.height() as f32];
    let positions = STRIP_CORNERS.map(|c| rasteriser_position(corner_pixel(rect, c), viewport));
    for_each_covered(rect, target.size(), |x, y, centre| {
        let value = interpolate_strip(&positions, &values, centre);
        if let Some(color) = shade(centre, value) {
            target.write(x, y, color, may_hide);
        }
    });
}

/// A quad with `local` interpolated from `(corner - 0.5) * size`, as quad.wgsl's `vs_main`
/// writes it.
pub(super) fn draw_quad(target: &mut Target, quad: &QuadInstance) {
    let varying = quad_vs_main(quad);
    let size = [quad.bounds[2], quad.bounds[3]];
    let values = STRIP_CORNERS.map(|c| [(c[0] - 0.5) * size[0], (c[1] - 0.5) * size[1]]);
    draw_strip(
        target,
        rect_of(quad.bounds),
        values,
        true,
        |centre, local| quad_fs_main_at(&varying, centre, local),
    );
}

/// A shadow with `local` interpolated from `pixel - (bounds.xy + half_size)`, as shadow.wgsl's
/// `vs_main` writes it.
pub(super) fn draw_shadow(target: &mut Target, shadow: &ShadowInstance) {
    let varying = shadow_flat_outputs(shadow);
    let drawn = shadow_vs_main(shadow);
    let [x, y, w, h] = shadow.bounds;
    let centre = [x + w * 0.5, y + h * 0.5];
    let values = STRIP_CORNERS.map(|c| minus(corner_pixel(drawn, c), centre));
    draw_strip(target, drawn, values, false, |position, local| {
        shadow_fs_main_at(&varying, position, local)
    });
}

/// A grey glyph with `uv` interpolated from the source rectangle's corners.
pub(super) fn draw_glyph(target: &mut Target, glyph: &GlyphInstance, atlas: &ReferenceAtlas) {
    let Some(side) = atlas.side() else {
        return;
    };
    let varying = glyph_vs_main(glyph, side as f32);
    let values = STRIP_CORNERS.map(|c| varying.corner_uv(c));
    draw_strip(
        target,
        rect_of(glyph.bounds),
        values,
        false,
        |centre, uv| glyph_fs_main(&varying, centre, uv, atlas),
    );
}

/// A colour glyph with `uv` interpolated from the source rectangle's corners.
pub(super) fn draw_color_glyph(
    target: &mut Target,
    glyph: &ColorGlyphInstance,
    atlas: &ReferenceAtlas,
) {
    let Some(side) = atlas.side() else {
        return;
    };
    let varying = color_glyph_vs_main(glyph, side as f32);
    let values = STRIP_CORNERS.map(|c| varying.corner_uv(c));
    draw_strip(
        target,
        rect_of(glyph.bounds),
        values,
        false,
        |centre, uv| color_glyph_fs_main(&varying, centre, uv, atlas),
    );
}

/// A picture with `local` and its texel position both interpolated from the strip's corners, as
/// the interpolating `vs_main` of `picture.wgsl` writes them: two varyings, each the barycentric
/// sum over the same triangle.
pub(super) fn draw_picture(
    target: &mut Target,
    varying: &PictureVarying,
    rect: Rect,
    texture: &PictureTexture,
) {
    let viewport = [target.width() as f32, target.height() as f32];
    let positions = STRIP_CORNERS.map(|c| rasteriser_position(corner_pixel(rect, c), viewport));
    let locals = STRIP_CORNERS.map(|c| varying.corner_local(c));
    let texels = STRIP_CORNERS.map(|c| varying.corner_texel(c));
    for_each_covered(rect, target.size(), |x, y, centre| {
        let local = interpolate_strip(&positions, &locals, centre);
        let texel = interpolate_strip(&positions, &texels, centre);
        if let Some(color) = picture_fs_main_at(varying, centre, local, texel, texture) {
            target.write(x, y, color, false);
        }
    });
}
