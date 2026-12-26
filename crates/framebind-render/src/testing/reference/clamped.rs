//! The clamped routing of stage 1: the clip is applied to the rectangle a primitive covers,
//! not to each pixel.
//!
//! The clamped shaders' vertex stage clamps each corner of a quad, shadow or glyph to the clip
//! snapped to whole pixels (`clip::snap_clip`), and their fragment stage has no clip test. On
//! the CPU that is the pixels the rectangle covers, limited to the snapped clip's columns and
//! rows. The coordinates are the position ones (stage 1 needs stage 0b), so a pixel's value
//! does not depend on where the quad was cut.
//!
//! A line is not clamped, because its quad is turned. A line whose drawn extent lies inside its
//! clip (`lines::line_inside_clip`) draws with no clip test, as `line_clamped.wgsl` does; one
//! that crosses its clip keeps `outside_clip`, as `line.wgsl` does.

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

/// Draws instance `i` of `kind` (`at` is the kind and the index) with no per-pixel clip test,
/// except for a line that crosses its clip. `scene` holds the lines the router reads, the glass
/// surfaces, each drawn as its fallback quad, and the slot of each picture.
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

/// Draws line `i` of `scene`, whose instance is `line`: with no clip test when it lies inside
/// its clip, with the test when it crosses it.
fn draw_routed_line(target: &mut Target, scene: &Scene, i: usize, line: &LineInstance) {
    let c = &scene.lines[i];
    if line_inside_clip(&c.item, c.clip, target.size()) {
        draw_line_without_test(target, line);
    } else {
        draw_line(target, line);
    }
}

/// Draws `line` with no clip test: `fs_main` of `line_clamped.wgsl`. Right only for a line that
/// lies inside its clip.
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

/// Draws nothing while the atlas has no texture, as the backend skips glyph batches then.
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

/// Draws nothing while the colour atlas has no texture.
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
