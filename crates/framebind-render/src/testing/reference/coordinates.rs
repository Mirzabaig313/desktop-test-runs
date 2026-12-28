//! The two ways a fragment shader gets its coordinates (`local` or `uv`).
//!
//! The position shaders compute them from the pixel centre. The older shaders write them at the
//! quad's corners, and the rasteriser interpolates. That is modelled here in `f32`: the corners go
//! through clip space and back, are snapped to the sub-pixel grid, and the value is the barycentric
//! sum over the pixel's triangle.
//!
//! Whether a GPU interpolates from the snapped or the unsnapped corners is not known. The model
//! takes the snapped ones, which differ more from the position shaders.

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

/// How a render gets the coordinates of quads, shadows, glyphs and pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Coordinates {
    /// Computed from the pixel centre.
    Position,
    /// Interpolated from the quad's corners.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only tests render the interpolated routing")
    )]
    Interpolated,
}

/// The Vulkan minimum is 16 steps, and many devices have 256 (`subPixelPrecisionBits`).
const SUBPIXEL_STEPS_PER_PX: f32 = 256.0;

/// As `unit_corner` gives them.
const STRIP_CORNERS: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];

/// The order in which Vulkan draws the strip's two triangles.
const STRIP_TRIANGLES: [[usize; 3]; 2] = [[0, 1, 2], [1, 3, 2]];

/// `to_clip` and the viewport transform, each in `f32`, then the snap.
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

fn barycentric(a: [f32; 2], b: [f32; 2], c: [f32; 2], p: [f32; 2]) -> [f32; 3] {
    let area = cross(minus(b, a), minus(c, a));
    let l1 = cross(minus(p, a), minus(c, a)) / area;
    let l2 = cross(minus(b, a), minus(p, a)) / area;
    [1.0 - l1 - l2, l1, l2]
}

/// A centre on the shared edge that rounding puts outside both triangles takes the second.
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

fn corner_pixel(rect: Rect, corner: [f32; 2]) -> [f32; 2] {
    [rect.x + corner[0] * rect.w, rect.y + corner[1] * rect.h]
}

/// Draws `rect` with a value interpolated from `values`, one for each strip corner. `may_hide` is
/// as in [`Target::write`].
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

/// `local` as `vs_main` of quad.wgsl writes it.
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

/// `local` as `vs_main` of shadow.wgsl writes it.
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

/// A picture has two varyings, `local` and the texel position.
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
