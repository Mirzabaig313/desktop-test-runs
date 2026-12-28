//! The CPU reference renderer: draws a [`Scene`] into an RGBA8 sRGB image with the steps the GPU
//! takes. The GPU tests compare their frames with it.
//!
//! It is deterministic, so two ways to draw one scene (the clip test per pixel, clamped rectangles,
//! the opaque path, a partial redraw) give the same bytes when neither changes a pixel. That says
//! nothing about a GPU's own arithmetic. A frame read back from a GPU may differ:
//!
//! - Coverage: a pixel is covered when its centre lies inside the rectangle, left and top edges
//!   included. A GPU first snaps the vertices to a grid of often 1/256 px, so an edge that close to
//!   a pixel centre can go either way.
//! - Interpolation: positions inside a primitive are computed from the pixel centre. The GPU's
//!   rounding when it interpolates them, or snaps the vertices, is not modelled.
//! - `exp`, `sqrt` and `pow` have their own tolerance on a GPU, and here they are the host's.
//! - A filtered texel is blended in `f32`. A GPU's filter weights are fixed point.
//! - sRGB: decoded with a table made from the formula, and encoded to the nearest byte. A GPU may
//!   be a level off.
//! - Blending reads and writes 8 bits for every draw. Some GPUs keep more precision between draws.
//! - Not defined in WGSL, so not comparable: NaN and infinite values, and a shadow of negative
//!   height, whose `clamp` has its bounds swapped.
//!
//! [`render`] and the other functions here draw a glass surface as its fallback quad.
//! `render_glass` runs the glass pass.

mod atlas;
mod blend;
mod clamped;
mod coordinates;
mod depth_buffer;
// Test code only: random scenes are never part of a build.
#[cfg(test)]
pub(crate) mod fuzz;
#[cfg(any(test, feature = "glass"))]
pub(crate) mod glass;
mod image;
mod ordered;
mod pictures;
mod raster;
pub(crate) mod shaders;
mod swapchain;
mod target;

pub use self::atlas::ReferenceAtlases;
#[cfg(any(test, feature = "glass"))]
pub use self::glass::pass::{GlassFrame, GlassFrames, render_glass};
pub use self::image::Image;
pub use self::ordered::{OpaqueOrdering, OpaqueRendered};
pub use self::swapchain::{SimulatedFrame, SimulatedSwapchain};
pub use self::target::Rendered;
pub use crate::hash::fnv1a_64;
pub use crate::identity::{ImageDifference, compare_rgba};

#[cfg(test)]
pub(crate) use self::atlas::MAX_ATLAS_SIDE_PX;
#[cfg(test)]
pub(crate) use self::blend::srgb;
#[cfg(test)]
pub(crate) use self::raster::covered_pixels;

use self::atlas::ReferenceAtlas;
use self::blend::encode_pixel;
use self::coordinates::Coordinates;
use self::raster::for_each_fragment;
use self::shaders::{
    color_glyph_position_fs_main, color_glyph_position_vs_main, glyph_position_fs_main,
    glyph_position_vs_main, line_fs_main, line_quad_bounds, line_quad_contains, quad_fs_main,
    quad_vs_main, shadow_flat_outputs, shadow_fs_main, shadow_vs_main,
};
use self::target::Target;
use crate::color::{Rgba, to_linear_premul};
use crate::geometry::{Rect, Size};
use crate::instances::{
    ColorGlyphInstance, GlyphInstance, LineInstance, QuadInstance, ShadowInstance,
    glass_fallback_of,
};
use crate::scene::{Kind, Scene};
use crate::testing::{InstanceData, instances};

/// Draws `scene` over a surface of `surface` px cleared to `clear`, sampling `atlases`. Each
/// instance is one blended write per covered pixel. It allocates the image, 4 more bytes a pixel
/// and the scene's instance arrays.
pub fn render(scene: &Scene, clear: Rgba, surface: Size, atlases: &ReferenceAtlases) -> Rendered {
    render_with(scene, clear, surface, atlases, RENDER_COORDINATES)
}

/// [`render`] with each quad, shadow and glyph cut to its clip, snapped to whole pixels, in place
/// of a clip test per pixel. A line that lies inside its clip is not tested either. The pixels
/// equal [`render`]'s byte for byte.
pub fn render_clamped(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
) -> Rendered {
    render_routed(scene, clear, surface, atlases, Routing::Clamped)
}

/// Draws `scene` as the opaque path does: each large opaque quad is cut into an interior and
/// strips, and `ordering` keeps the paint order. The pixels equal [`render_clamped`]'s byte for
/// byte. The result also counts the fragments that depth rejects ([`OpaqueRendered`]).
///
/// # Panics
///
/// With [`OpaqueOrdering::Depth`], for a scene that needs more than 32,767 paint-order numbers. A
/// backend draws such a frame in runs. Also when the packer's numbers, run ranges or interiors are
/// wrong.
pub fn render_ordered(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
    ordering: OpaqueOrdering,
) -> OpaqueRendered {
    ordered::render_public(scene, clear, surface, atlases, ordering)
}

/// The coordinates of [`render`] and of the simulated swapchain, so that a partial and a full
/// redraw cannot differ in them.
const RENDER_COORDINATES: Coordinates = Coordinates::Position;

/// How a render applies the clip and where the shaders get their coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Routing {
    /// The fragment stage tests each pixel against the clip.
    FragmentClip(Coordinates),
    /// Quads, shadows and glyphs are cut to their snapped clip. Only a line that crosses its clip
    /// is tested per pixel. The coordinates are the position ones.
    Clamped,
}

/// [`render`] with other coordinates.
pub(crate) fn render_with(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
    coordinates: Coordinates,
) -> Rendered {
    render_routed(
        scene,
        clear,
        surface,
        atlases,
        Routing::FragmentClip(coordinates),
    )
}

pub(crate) fn render_routed(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
    routing: Routing,
) -> Rendered {
    let mut target = Target::new(Image::filled(surface, clear_pixel(clear)));
    draw_scene(&mut target, scene, atlases, routing);
    target.finish()
}

/// The bytes a `CLEAR` pass writes.
fn clear_pixel(clear: Rgba) -> [u8; 4] {
    encode_pixel(to_linear_premul(clear))
}

/// Every instance of `scene`, in draw order.
fn draw_scene(target: &mut Target, scene: &Scene, atlases: &ReferenceAtlases, routing: Routing) {
    let data = instances(scene);
    scene.for_each_batch(|batch| {
        for i in batch.range {
            let (kind, i) = (batch.kind, i as usize);
            match routing {
                Routing::FragmentClip(coordinates) => {
                    draw_instance(target, scene, &data, (kind, i), atlases, coordinates);
                }
                Routing::Clamped => {
                    clamped::draw_instance(target, scene, &data, (kind, i), atlases)
                }
            }
        }
    });
}

/// Draws instance `i` of `kind` (`at`) with the clip tested per pixel, a glass surface as its
/// fallback quad.
fn draw_instance(
    target: &mut Target,
    scene: &Scene,
    data: &InstanceData,
    at: (Kind, usize),
    atlases: &ReferenceAtlases,
    coordinates: Coordinates,
) {
    let (kind, i) = at;
    match (kind, coordinates) {
        (Kind::Shadow, Coordinates::Position) => draw_shadow(target, &data.shadows[i]),
        (Kind::Shadow, Coordinates::Interpolated) => {
            coordinates::draw_shadow(target, &data.shadows[i]);
        }
        (Kind::Quad, coordinates) => draw_quad_at(target, &data.quads[i], coordinates),
        (Kind::Glass, coordinates) => {
            draw_quad_at(target, &glass_fallback_of(&scene.glass[i]), coordinates);
        }
        (Kind::Picture, coordinates) => {
            pictures::draw(target, scene, (i, &data.pictures[i]), atlases, coordinates);
        }
        (Kind::Line, _) => draw_line(target, &data.lines[i]),
        (Kind::Glyph, Coordinates::Position) => draw_glyph(target, &data.glyphs[i], &atlases.grey),
        (Kind::Glyph, Coordinates::Interpolated) => {
            coordinates::draw_glyph(target, &data.glyphs[i], &atlases.grey);
        }
        (Kind::ColorGlyph, Coordinates::Position) => {
            draw_color_glyph(target, &data.color_glyphs[i], &atlases.color);
        }
        (Kind::ColorGlyph, Coordinates::Interpolated) => {
            coordinates::draw_color_glyph(target, &data.color_glyphs[i], &atlases.color);
        }
    }
}

fn rect_of([x, y, w, h]: [f32; 4]) -> Rect {
    Rect { x, y, w, h }
}

fn draw_shadow(target: &mut Target, shadow: &ShadowInstance) {
    let varying = shadow_flat_outputs(shadow);
    let (size, pass) = (target.size(), target.pass());
    for_each_fragment(shadow_vs_main(shadow), size, pass, |x, y, position| {
        if let Some(color) = shadow_fs_main(&varying, position) {
            target.write(x, y, color, false);
        }
    });
}

fn draw_quad_at(target: &mut Target, quad: &QuadInstance, coordinates: Coordinates) {
    match coordinates {
        Coordinates::Position => draw_quad(target, quad),
        Coordinates::Interpolated => coordinates::draw_quad(target, quad),
    }
}

fn draw_quad(target: &mut Target, quad: &QuadInstance) {
    let (size, pass) = (target.size(), target.pass());
    let varying = quad_vs_main(quad);
    for_each_fragment(rect_of(quad.bounds), size, pass, |x, y, position| {
        if let Some(color) = quad_fs_main(&varying, position) {
            target.write(x, y, color, true);
        }
    });
}

fn draw_line(target: &mut Target, line: &LineInstance) {
    draw_line_shaded(target, line, line_fs_main);
}

/// Draws `line` over the pixel centres of its rotated quad. `shade` gives `None` where the fragment
/// is discarded.
fn draw_line_shaded(
    target: &mut Target,
    line: &LineInstance,
    shade: impl Fn(&LineInstance, [f32; 2]) -> Option<[f32; 4]>,
) {
    let (size, pass) = (target.size(), target.pass());
    for_each_fragment(line_quad_bounds(line), size, pass, |x, y, position| {
        if !line_quad_contains(line, position) {
            return;
        }
        if let Some(color) = shade(line, position) {
            target.write(x, y, color, false);
        }
    });
}

/// Draws nothing while the atlas has no texture, as a backend does.
fn draw_glyph(target: &mut Target, glyph: &GlyphInstance, atlas: &ReferenceAtlas) {
    let Some(side) = atlas.side() else {
        return;
    };
    let (size, pass) = (target.size(), target.pass());
    let varying = glyph_position_vs_main(glyph, side as f32);
    for_each_fragment(rect_of(glyph.bounds), size, pass, |x, y, position| {
        if let Some(color) = glyph_position_fs_main(&varying, position, atlas) {
            target.write(x, y, color, false);
        }
    });
}

fn draw_color_glyph(target: &mut Target, glyph: &ColorGlyphInstance, atlas: &ReferenceAtlas) {
    let Some(side) = atlas.side() else {
        return;
    };
    let (size, pass) = (target.size(), target.pass());
    let varying = color_glyph_position_vs_main(glyph, side as f32);
    for_each_fragment(rect_of(glyph.bounds), size, pass, |x, y, position| {
        if let Some(color) = color_glyph_position_fs_main(&varying, position, atlas) {
            target.write(x, y, color, false);
        }
    });
}

#[cfg(test)]
mod tests;
