//! The CPU reference renderer: draws a [`Scene`] into an RGBA8 sRGB image with the steps the
//! GPU takes, deterministically, so two routings of one scene can be compared byte for byte.
//!
//! **What it proves, and what it does not.** Two renderings of one scene through two routings
//! (the same scene with and without the clear-colour rule; later, today's path against a
//! stage's) give the same bytes on the CPU when the routing changes no pixel: both arms run
//! the same maths here. It does not prove what a GPU computes: the GPU's interpolation,
//! sub-pixel snapping and blending precision are not modelled. Only a readback from the
//! device shows those.
//!
//! How exact each step is:
//!
//! | Step | The reference does | The GPU does | Consequence |
//! | --- | --- | --- | --- |
//! | Coverage | A pixel is covered when its centre `(n + 0.5, m + 0.5)` lies inside the rectangle, left and top edges included, right and bottom excluded (a negative size covers the other way) | The inside test on vertex positions snapped to the device's sub-pixel grid (`subPixelPrecisionBits`, often 8). For a centre exactly on an edge, the Vulkan specification (Rasterization, Basic Polygon Rasterization) requires only that exactly one of two polygons sharing the edge covers it, not which one; that the device includes left and top edges is not confirmed | Differs for an edge within 1/256 px of a pixel centre, and possibly for a centre exactly on an edge; both arms of an A/B share it |
//! | Clip | The `outside_clip` test, at the pixel centre. The clamped routing of stage 1 draws only the pixels of the clip snapped to whole pixels (`clip/mod.rs`) for a quad, a shadow and a glyph, with no test per pixel; a line draws with no test when its quad lies inside the snapped clip (`lines/mod.rs`) and keeps the test when it crosses | The same test in the fragment shader. The clamped shaders clamp each corner to the snapped clip in the vertex stage and do not test; `line_clamped` does not test either, and draws only the lines that lie inside | Equal in form. The clamp's pixels are the test's pixels by the argument in `clip/mod.rs`; the GPU's rasteriser holding a clamped edge exactly is not modelled |
//! | Quads | The fragment maths of `quad.wgsl` in `f32`, with `local` computed from the pixel centre (position-derived) | `local` interpolated from the vertices, with the interpolator's rounding; the vertex positions snap to the sub-pixel grid while `local` is interpolated from the unsnapped values | Equal in exact arithmetic. The GPU's rounding is not modelled, and neither is the snap: at a fractional edge the snapped edge and the unsnapped `local` disagree by up to about 1/512 px, about half an 8-bit step on an antialiasing ramp |
//! | Glass | The fallback quad (`instances::glass_fallback_of`) in the surface's place, as a quad. The whole pass (the half-size backdrop, its blur, the composite) is `glass/pass.rs` (`render_glass`) | The same quad, with the quad pipeline, on a backend that does not run the glass pass (without the `glass` feature or with the pass off). Metal's pass and Vulkan's are compared with `render_glass` | As quads |
//! | Shadows | The fragment maths of `shadow.wgsl` in `f32`, with `local` computed from the pixel centre; `exp` and `sqrt` from the platform's maths library | Before stage 0b: `local` interpolated from the vertices; the GPU's `exp` and `sqrt` have their own tolerance | Equal in exact arithmetic; the GPU's rounding is not modelled, and the golden hashes of a shadow bind to the host's maths library |
//! | Lines | `line.wgsl`'s maths at the pixel centre, for the pixel centres inside the line's rotated quad (the bounding box holds more, which have coverage 0 and no fragment on a GPU) | The same maths in the rotated quad | Equal in form |
//! | Shadow of negative height | The column's `clamp` as `min(max(e, low), high)`, which is `high` for `low > high`: nothing is drawn | WGSL leaves `clamp` undefined for `low > high`, and a GPU may return the median | Not claimed equal there |
//! | Non-finite values | The maths gives a defined `f32` result for an infinite or NaN input, and the rasteriser covers nothing for a NaN edge (`raster.rs`) | WGSL leaves such arithmetic undefined, and a GPU's rasteriser may drop or clip the primitive | Not claimed equal |
//! | Glyphs | A glyph whose bounds have the size of its `uv` rectangle: the nearest texel at `floor(uv × side)`, clamped to the atlas, coverage = byte / 255, times the colour. Any other glyph (the flag `any(bounds.zw != uv.zw)` of the vertex stage): the bilinear blend of the four texels around `uv × side - 0.5`, clamped to the atlas, in `f32` | `textureSampleLevel` with a nearest, clamp-to-edge sampler, or with the linear one for a flagged glyph | Equal in exact arithmetic for the nearest read. The linear read is equal in form: a GPU's filter weights are fixed point with fewer fraction bits, so it may differ in the last bit |
//! | Colour glyphs | The same texel choice and flag; the texel's sRGB colour decoded by the table below (before the blend, as the format filters decoded values), premultiplied by its alpha, times the opacity | The sampler's sRGB decode (an implementation may use its own table within the format's tolerance) | Close, not claimed equal |
//! | Pictures | The picture functions of `shaders.rs` in `f32`: the clip test; a quad's rounded coverage; the texel position held inside `uv` inset by half a texel and normalised by the slot texture's size; the nearest texel when the picture's size equals its source rectangle's, else the bilinear blend (clamp to edge); then form U (the encoded premultiplied bytes filtered, divided by alpha held to 1, decoded with the sRGB formula the table is made with, multiplied by alpha) or form S (each texel decoded by the table before the filter); the darken on the colour, the opacity and coverage on all four. A slot with no texture draws nothing. `render_ordered` draws each picture from the scene's instances, the packer packing none, at the number after the last one given | The picture shaders copy this maths (a snapshot test in `src/shaders/pictures/tests.rs`); the backends draw them, and a glass backdrop holds them. A GPU's filter weights are fixed point, and in form S its sRGB decode may use its own table | Form U read 1:1 equal in exact arithmetic; a filtered read equal in form, as a glyph's; form S close, as a colour glyph's. The same pictures in an emulated atlas (a one-texel gutter, `uv` offset to the region) draw within one level of a texture per slot, for a source rectangle inside the picture with sides of at least one texel; a side under one texel, drawn scaled, reads the texel next to its middle, which at the picture's edge is the gutter in the atlas and the edge texel from a texture of its own (31 levels apart in the test). The interpolated routing is within one level of the position routing, on at most 12 of the test's 4,096 pixels with the pictures alone (6 measured), against a quad's 0.1%. `render_ordered` differs where pictures alone lie between two quad batches, which the packer joins into one run drawn before them |
//! | Blending | Premultiplied over in linear `f32`: read the 8-bit sRGB destination, decode, blend, encode with round-to-nearest, write 8 bits. Each primitive is one write | The attachment is `*_SRGB`; blending runs in linear; the tile may keep more precision between draws on some GPUs (not confirmed for Mali) | Per-draw 8-bit quantisation is modelled; both arms of an A/B share it |
//! | Clear | `to_linear_premul(clear)` encoded to 8-bit sRGB | The clear value converted by the pass | Equal in form |
//! | sRGB | Colour channels only (alpha is linear). Decode by a 256-entry table made with the formula and checked by a test; encode by searching the table of encoded midpoints, so no `powf` in the per-pixel path | The format's conversion, within the tolerance the format allows | Encode is exact against the table; a GPU's encode may differ by one level for a value at a midpoint (not confirmed) |
//! | Frames on a kept image | `SimulatedSwapchain` draws a sequence on 2 to 5 images in rotation. Full damage is a `CLEAR` pass. A region is a `LOAD` pass: the image keeps its pixels, the region's rectangles are set to the clear colour, and every instance is drawn with the writes outside the rectangles dropped (the tests also run the pass over the bounding box, clearing and drawing the whole box) | A `LOAD` render pass with the region's bounding box as render area and scissor, the colour cleared over it; no backend draws a frame this way | The clear inside the region is part of the model, since a `LOAD` keeps the old frame's pixels and no instance repaints the background. Whether a device keeps an image's content between present and acquire is not modelled: the retention check on the device reads it |
//! | Opaque path (stage 2, `render_ordered`) | The packer's split frame drawn with depth (pass A: interiors nearest first, LESS with write, blending off, a CPU D16 cleared to 1.0; pass B: the rest in paint order, LESS, no write) and in runs (each run's interiors, then its strips), both equal to the clamped routing's image (`ordered.rs`) | The same two passes with the GPU's depth conversion (one of the two nearest steps), its early or late test, tile memory and its blending-off write | Equal in form. The order does not depend on the conversion's rounding (nearest, floor and ceil are modelled); whether a GPU writes the interior's bytes with blending off as the blend at alpha 1 writes them is read from the device |
//!
//! Work is proportional to the covered area: each primitive visits only the pixels its
//! rectangle covers on the surface. The image is the one allocation per pixel buffer; the
//! instance arrays are collected once per render.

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

/// `scene` drawn over a surface of `surface` px cleared to `clear`, sampling `atlases`: batch
/// by batch in draw order, each batch's instances in order, each instance one blended write
/// per covered pixel. The result holds the image and the count of writes a later opaque quad
/// hid ([`Rendered::hidden_writes`]). It allocates the image, `4 * surface.w * surface.h`
/// bytes, a counter of 4 bytes a pixel, and the scene's instance arrays.
pub fn render(scene: &Scene, clear: Rgba, surface: Size, atlases: &ReferenceAtlases) -> Rendered {
    render_with(scene, clear, surface, atlases, RENDER_COORDINATES)
}

/// [`render`] with the clamped routing of stage 1: each quad, shadow, glyph and colour glyph is
/// cut to its clip snapped to whole pixels and no pixel of them is tested against the clip,
/// and a line that lies inside its clip draws with no test too. The pixels equal [`render`]'s
/// byte for byte, and the tests that hold the two equal check the routing. The allocations are
/// [`render`]'s.
pub fn render_clamped(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
) -> Rendered {
    render_routed(scene, clear, surface, atlases, Routing::Clamped)
}

/// `scene` as the opaque path of stage 2 draws it: the packer's own output (each opaque quad cut
/// into an interior and strips, each primitive numbered in paint order), drawn in `ordering`.
/// The pixels equal [`render_clamped`]'s byte for byte, and the tests that hold the two equal
/// check the opaque path's cut, its numbers and its orders. The result also counts the pass B
/// fragments that depth rejects ([`OpaqueRendered`]).
///
/// It allocates the image, the packed frame (every instance and every interior), a depth
/// attachment of 2 bytes a pixel in [`OpaqueOrdering::Depth`], and the scene's instance arrays.
///
/// # Panics
///
/// With [`OpaqueOrdering::Depth`] for a scene whose frame needs more paint-order numbers than
/// `MAX_DEPTH_SEQUENCE` (32,767), which depth cannot order (the backend draws such a frame in
/// runs), and when the
/// packer's output breaks its own rules: a wrong number, run range or interior.
pub fn render_ordered(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
    ordering: OpaqueOrdering,
) -> OpaqueRendered {
    ordered::render_public(scene, clear, surface, atlases, ordering)
}

/// The coordinates [`render`] draws with, and the simulated swapchain's `LOAD` pass too, so a
/// frame drawn in a region and the full redraw it is compared with cannot differ in routing.
const RENDER_COORDINATES: Coordinates = Coordinates::Position;

/// How a render clips a primitive and where the shaders get their coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Routing {
    /// The fragment stage tests each pixel against the clip (`outside_clip`), with the
    /// coordinates `Coordinates` says: today's shaders and stage 0b's.
    FragmentClip(Coordinates),
    /// Stage 1: each quad, shadow and glyph is cut to its snapped clip and no pixel is tested
    /// against the clip; the coordinates are the position ones. A line draws with no test when
    /// its quad lies inside its snapped clip, and keeps the test when it crosses.
    Clamped,
}

/// [`render`] with the coordinates of a quad, a shadow and a glyph taken from the position
/// (stage 0b's shaders) or interpolated from the vertices (today's), as `coordinates` says,
/// and the clip tested per pixel.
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

/// [`render`] through the routing `routing` says.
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

/// The bytes a `CLEAR` pass to `clear` writes.
fn clear_pixel(clear: Rgba) -> [u8; 4] {
    encode_pixel(to_linear_premul(clear))
}

/// Every instance of `scene` drawn into `target`, batch by batch in draw order.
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

/// Instance `i` of `kind` (`at` is the kind and the index) drawn with the clip tested per pixel.
/// `scene` holds the glass surfaces, each drawn as its fallback quad.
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

/// `quad` drawn with the clip tested per pixel and its coordinates as `coordinates` says.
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

/// Draws `line` over the pixel centres of its rotated quad, each shaded by `shade`, which gives
/// `None` where the fragment is discarded.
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

/// Draws nothing while the atlas has no texture, as the backend skips glyph batches then.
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

/// Draws nothing while the colour atlas has no texture, as the backend skips colour glyph
/// batches then.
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
