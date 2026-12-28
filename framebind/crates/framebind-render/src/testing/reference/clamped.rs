//! The clamped routing: the clip cuts the rectangle a primitive covers, and no pixel is tested.
//!
//! The vertex stage of the clamped shaders holds each corner inside the clip snapped to whole
//! pixels. The coordinates come from the pixel centre, so a pixel's value does not depend on where
//! the quad was cut. A line's quad is rotated, so it cannot be cut this way. It is drawn without a
//! test only when it lies inside its clip.

use super::pictures;
use super::raster::for_each_covered_within;
use super::shaders::{
    color_glyph_position_shade, color_glyph_position_vs_main, glyph_position_shade,
    glyph_position_vs_main, line_shade, quad_shade, quad_vs_main, shadow_flat_outputs,
    shadow_shade, shadow_vs_main,
};
use super::target::Target;
use super::{ReferenceAtlases, draw_line, draw_line_shaded, rect_of};
use crate::clip::snap_clip;
use crate::instances::{
    ColorGlyphInstance, GlyphInstance, LineInstance, QuadInstance, ShadowInstance,
    glass_fallback_of,
};
use crate::lines::line_inside_clip;
use crate::scene::{Kind, Scene};
use crate::testing::InstanceData;

/// Draws instance `i` of `kind` (`at`), a glass surface as its fallback quad.
pub(super) fn draw_instance(
    target: &mut Target,
    scene: &Scene,
    data: &InstanceData,
    at: (Kind, usize),
    atlases: &ReferenceAtlases,
) {
    let (kind, i) = at;
    match kind {
        Kind::Shadow => draw_shadow(target, &data.shadows[i]),
        Kind::Quad => draw_quad(target, &data.quads[i]),
        Kind::Glass => draw_quad(target, &glass_fallback_of(&scene.glass[i])),
        Kind::Picture => pictures::draw_clamped(target, scene, (i, &data.pictures[i]), atlases),
        Kind::Line => draw_routed_line(target, scene, i, &data.lines[i]),
        Kind::Glyph => draw_glyph(target, &data.glyphs[i], atlases),
        Kind::ColorGlyph => draw_color_glyph(target, &data.color_glyphs[i], atlases),
    }
}

fn draw_routed_line(target: &mut Target, scene: &Scene, i: usize, line: &LineInstance) {
    let c = &scene.lines[i];
    if line_inside_clip(&c.item, c.clip, target.size()) {
        draw_line_without_test(target, line);
    } else {
        draw_line(target, line);
    }
}

/// Right only for a line that lies inside its clip.
pub(super) fn draw_line_without_test(target: &mut Target, line: &LineInstance) {
    draw_line_shaded(target, line, |l, centre| Some(line_shade(l, centre)));
}

fn draw_shadow(target: &mut Target, shadow: &ShadowInstance) {
    let varying = shadow_flat_outputs(shadow);
    let clip = snap_clip(shadow.clip, target.size());
    for_each_covered_within(
        shadow_vs_main(shadow),
        target.size(),
        clip,
        |x, y, centre| {
            let color = shadow_shade(&varying, varying.position_local(centre));
            target.write(x, y, color, false);
        },
    );
}

pub(super) fn draw_quad(target: &mut Target, quad: &QuadInstance) {
    let varying = quad_vs_main(quad);
    let clip = snap_clip(quad.clip, target.size());
    for_each_covered_within(rect_of(quad.bounds), target.size(), clip, |x, y, centre| {
        let color = quad_shade(&varying, varying.position_local(centre));
        target.write(x, y, color, true);
    });
}

/// Draws nothing while the atlas has no texture, as a backend does.
fn draw_glyph(target: &mut Target, glyph: &GlyphInstance, atlases: &ReferenceAtlases) {
    let Some(side) = atlases.grey.side() else {
        return;
    };
    let varying = glyph_position_vs_main(glyph, side as f32);
    let clip = snap_clip(glyph.clip, target.size());
    for_each_covered_within(
        rect_of(glyph.bounds),
        target.size(),
        clip,
        |x, y, centre| {
            let color = glyph_position_shade(&varying, centre, &atlases.grey);
            target.write(x, y, color, false);
        },
    );
}

fn draw_color_glyph(target: &mut Target, glyph: &ColorGlyphInstance, atlases: &ReferenceAtlases) {
    let Some(side) = atlases.color.side() else {
        return;
    };
    let varying = color_glyph_position_vs_main(glyph, side as f32);
    let clip = snap_clip(glyph.clip, target.size());
    for_each_covered_within(
        rect_of(glyph.bounds),
        target.size(),
        clip,
        |x, y, centre| {
            let color = color_glyph_position_shade(&varying, centre, &atlases.color);
            target.write(x, y, color, false);
        },
    );
}
