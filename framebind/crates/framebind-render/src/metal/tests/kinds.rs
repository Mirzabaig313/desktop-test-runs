//! Frames drawn on a real Metal device and read back: checked byte for byte at pixel centres
//! away from every edge, with whole-pixel rectangles and colours of 0 and 255 channels, then
//! against the CPU reference within `MAX_METAL_CHANNEL_DELTA` for each kind of primitive.

use std::mem::size_of;

use super::super::Renderer;
use super::{
    CLEAR, assert_within_metal_bound, atlas_uploads, bias_colours, draw_image, has_edge_tie,
    has_non_finite, metal_or_skip, quad, quad_off_surface, surface, whole_pixel_quad,
};
use crate::backend::WARN_RING_OVERFLOW;
use crate::backend::Warning;
use crate::color::Rgba;
use crate::frame::{FRAMES_IN_FLIGHT, RING_BYTES};
use crate::geometry::Rect;
use crate::identity::compare_rgba;
use crate::instances::QuadInstance;
use crate::scene::{Clipped, ColorGlyph, Glyph, Kind, Line, NO_CLIP, Quad, Scene, Shadow};
use crate::testing::reference::{Image, ReferenceAtlases, render};

const BLACK: Rgba = Rgba(0, 0, 0, 255);
const RED: Rgba = Rgba(255, 0, 0, 255);
const GREEN: Rgba = Rgba(0, 255, 0, 255);
const BLUE: Rgba = Rgba(0, 0, 255, 255);

/// Whether pixel `(x, y)` holds `rgba`. A failed test names the check, never the pixel (rule 7).
fn has_pixel(image: &Image, x: u32, y: u32, rgba: [u8; 4]) -> bool {
    image.pixel(x, y) == rgba
}

#[test]
fn a_top_left_quad_lands_top_left() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(64))) else {
        return;
    };
    let mut scene = Scene::default();
    scene.push_quad(quad(0.0, 0.0, 32.0, 32.0, RED));
    scene.push_quad(quad(32.0, 32.0, 32.0, 32.0, GREEN));
    let image = draw_image(&mut renderer, &scene, Vec::new(), BLACK);
    assert!(has_pixel(&image, 8, 8, [255, 0, 0, 255]), "top left");
    assert!(has_pixel(&image, 48, 48, [0, 255, 0, 255]), "bottom right");
    assert!(has_pixel(&image, 48, 8, [0, 0, 0, 255]), "top right");
    assert!(has_pixel(&image, 8, 48, [0, 0, 0, 255]), "bottom left");
}

#[test]
fn a_later_batch_draws_its_own_instances() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(64))) else {
        return;
    };
    let mut scene = Scene::default();
    scene.push_quad(quad(0.0, 0.0, 32.0, 64.0, RED));
    // A shadow over the first quad starts a layer, so the second quad is a batch of its own that
    // begins at instance 1 of the quad array. Its colour has no alpha: it draws nothing.
    scene.push_shadow(Shadow {
        bounds: Rect {
            x: 4.0,
            y: 4.0,
            w: 8.0,
            h: 8.0,
        },
        radius: 0.0,
        blur: 0.0,
        color: Rgba(0, 0, 0, 0),
    });
    scene.push_quad(quad(32.0, 0.0, 32.0, 64.0, BLUE));
    let quad_batches: Vec<_> = scene
        .batches()
        .into_iter()
        .filter(|batch| batch.kind == Kind::Quad)
        .collect();
    assert_eq!(quad_batches.len(), 2);
    assert_eq!(quad_batches[1].range, 1..2);
    let image = draw_image(&mut renderer, &scene, Vec::new(), BLACK);
    assert!(has_pixel(&image, 16, 32, [255, 0, 0, 255]), "left half");
    assert!(has_pixel(&image, 48, 32, [0, 0, 255, 255]), "right half");
}

#[test]
fn an_empty_scene_draws_the_clear() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    for clear in [
        BLACK,
        Rgba(255, 255, 255, 255),
        Rgba(255, 0, 255, 255),
        Rgba(0, 255, 0, 255),
    ] {
        let scene = Scene::default();
        let image = draw_image(&mut renderer, &scene, Vec::new(), clear);
        let expected = render(&scene, clear, surface(16), &ReferenceAtlases::new()).image;
        assert!(image.pixels == expected.pixels, "the clear bytes");
    }
}

#[test]
fn an_oversized_scene_drops_and_warns() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    let frame_bytes = RING_BYTES / u64::from(FRAMES_IN_FLIGHT);
    let count = frame_bytes / size_of::<QuadInstance>() as u64 + 1;
    let mut scene = Scene::default();
    for _ in 0..count {
        scene.push_quad(quad(0.0, 0.0, 16.0, 16.0, RED));
    }
    renderer
        .draw(&scene, Vec::new(), BLACK)
        .expect("an oversized frame draws");
    assert_eq!(
        renderer.take_warnings(),
        [Warning {
            kind: WARN_RING_OVERFLOW,
            count: 1
        }]
    );
    renderer.read_image().expect("the frame reads back");
}

/// Wraps `item` as a scene entry with no clip and no darken, for a push straight into the
/// scene's vectors. It skips the checks of `Scene::push_*` that drop a non-finite value, and so
/// breaks on purpose the invariant `Scene::lines` documents (a width already checked and
/// clamped): the test sends the GPU values that the fuzzer's rate can reach.
fn raw<T>(item: T) -> Clipped<T> {
    Clipped {
        item,
        clip: NO_CLIP,
        darken: 0,
    }
}

#[test]
fn non_finite_values_draw_without_error() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(32))) else {
        return;
    };
    let mut scene = Scene::default();
    let odd = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    for value in odd {
        let mut shape = quad(value, 4.0, 16.0, 16.0, RED);
        shape.radii = [value, 2.0, value, 0.0];
        shape.border_width = value;
        scene.quads.push(raw(shape));
        scene.quads.push(raw(quad(4.0, 4.0, value, value, GREEN)));
        scene.shadows.push(raw(Shadow {
            bounds: Rect {
                x: 4.0,
                y: 4.0,
                w: 16.0,
                h: 16.0,
            },
            radius: value,
            blur: value,
            color: BLUE,
        }));
        scene.lines.push(raw(Line {
            from: [value, 0.0],
            to: [8.0, value],
            width: value,
            color: RED,
        }));
    }
    renderer
        .draw(&scene, Vec::new(), BLACK)
        .expect("the frame draws");
    renderer.read_image().expect("the frame reads back");
}

/// A scene and its clear colour, made from one colour of the exact test.
type SceneOf = fn(Rgba) -> (Scene, Rgba);

/// The clear under the whole-pixel quads of the exact test.
const FIXED_CLEAR: Rgba = Rgba(40, 80, 120, 255);

/// Draws one opaque frame for each of `colours` through `scene_of`, and counts the images and the
/// pixels that differ from the reference byte for byte.
fn exact_mismatches(
    renderer: &mut Renderer,
    colours: &[Rgba],
    scene_of: impl Fn(Rgba) -> (Scene, Rgba),
) -> (u64, u64) {
    let (mut images, mut pixels) = (0, 0);
    for &colour in colours {
        let (scene, clear) = scene_of(colour);
        let reference = render(&scene, clear, surface(64), &ReferenceAtlases::new()).image;
        let image = draw_image(renderer, &scene, Vec::new(), clear);
        let difference = compare_rgba(&reference.pixels, &image.pixels, reference.width);
        images += u64::from(difference.differing_pixels > 0);
        pixels += difference.differing_pixels;
    }
    (images, pixels)
}

/// Where nothing blends, Metal and the reference agree on every byte: an opaque clear alone, an
/// opaque clear with a draw that covers no pixel, and whole-pixel opaque quads over an opaque
/// clear, each for all 256 greys and for every colour with channels in steps of 17 (4,096). The
/// 4-level allowance of the other comparisons would hide a bias that moves every pixel by one
/// level; this test does not. A failure names the case and counts, never a pixel.
#[test]
fn opaque_colours_match_the_reference_exactly() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(64))) else {
        return;
    };
    let (greys, mid_tones) = bias_colours();
    let mut failures = Vec::new();
    for (set, colours) in [("greys", &greys), ("mid-tones", &mid_tones)] {
        let cases: [(&str, SceneOf); 3] = [
            ("a clear alone", |colour| (Scene::default(), colour)),
            ("a clear with a draw that covers nothing", |colour| {
                (quad_off_surface(), colour)
            }),
            ("whole-pixel quads over a clear", |colour| {
                (whole_pixel_quad(colour), FIXED_CLEAR)
            }),
        ];
        for (case, scene_of) in cases {
            let (images, pixels) = exact_mismatches(&mut renderer, colours, scene_of);
            if pixels > 0 {
                failures.push(format!(
                    "{case}, {set}: {images} images and {pixels} pixels differ"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("; "));
}

/// Draws `scene` on a `side` by `side` surface and holds it to the Metal bound with the known
/// atlases. The bound leaves out a scene with a non-finite value and a scene with a quad, shadow
/// or glyph edge within 1/256 px of a pixel-centre line, so each test refuses its own scene for
/// either before it draws, and a later edit cannot slip one in.
fn assert_kind_within_bound(name: &str, scene: &Scene, clear: Rgba, side: u32) {
    assert!(!has_non_finite(scene), "{name}: a non-finite value");
    assert!(!has_edge_tie(scene), "{name}: an edge on a pixel centre");
    assert_within_metal_bound(name, scene, atlas_uploads(), clear, surface(side));
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn rounded(bounds: Rect, radii: [f32; 4], fill: Rgba, border_width: f32, border: Rgba) -> Quad {
    Quad {
        bounds,
        radii,
        fill,
        border_width,
        border,
    }
}

#[test]
fn quads_match_the_reference() {
    let mut scene = Scene::default();
    let none = Rgba(0, 0, 0, 0);
    let white = Rgba(255, 255, 255, 255);
    scene.push_quad(quad(4.0, 4.0, 16.0, 16.0, Rgba(200, 40, 40, 255)));
    scene.push_quad(rounded(
        rect(24.0, 4.0, 16.0, 16.0),
        [6.0; 4],
        Rgba(40, 160, 220, 255),
        0.0,
        none,
    ));
    scene.push_quad(rounded(
        rect(44.0, 4.0, 16.0, 16.0),
        [8.0, 2.0, 0.0, 5.0],
        Rgba(220, 120, 20, 255),
        0.0,
        none,
    ));
    scene.push_quad(rounded(
        rect(4.0, 24.0, 24.0, 16.0),
        [4.0; 4],
        Rgba(30, 30, 200, 255),
        2.0,
        white,
    ));
    scene.push_quad(rounded(
        rect(32.25, 24.25, 12.5, 14.5),
        [3.5; 4],
        Rgba(255, 200, 0, 255),
        0.0,
        none,
    ));
    scene.push_quad(quad(4.0, 44.0, 28.0, 18.0, Rgba(0, 0, 255, 255)));
    scene.push_quad(quad(6.0, 46.0, 20.0, 14.0, Rgba(255, 0, 0, 128)));
    scene.push_quad(rounded(
        rect(44.4375, 44.4375, 15.5, 15.5),
        [8.0; 4],
        Rgba(0, 255, 0, 100),
        3.0,
        Rgba(255, 255, 255, 160),
    ));
    assert_kind_within_bound("quads", &scene, CLEAR, 64);
}

#[test]
fn shadows_match_the_reference() {
    let mut scene = Scene::default();
    let shadow = |bounds, radius, blur, color| Shadow {
        bounds,
        radius,
        blur,
        color,
    };
    scene.push_shadow(shadow(
        rect(8.0, 8.0, 20.0, 20.0),
        4.0,
        2.0,
        Rgba(0, 0, 0, 160),
    ));
    scene.push_shadow(shadow(
        rect(36.0, 10.0, 16.0, 16.0),
        8.0,
        4.0,
        Rgba(20, 20, 120, 200),
    ));
    // The fractional one: a blur of 2.5 grows the bounds by 7.5 px a side.
    scene.push_shadow(shadow(
        rect(12.25, 38.25, 20.5, 16.5),
        2.5,
        2.5,
        Rgba(0, 0, 0, 255),
    ));
    assert_kind_within_bound("shadows", &scene, Rgba(200, 200, 210, 255), 64);
}

#[test]
fn lines_match_the_reference() {
    // `has_edge_tie` does not read lines, so no check catches a tie in this scene. The
    // coordinates of the axis-aligned lines are chosen by hand: each edge of the quad the vertex
    // stage draws (the half-width and 1 px of feather around the segment) lies 1/8 px or more
    // from every pixel-centre line. The slanted lines have no edge along one.
    let mut scene = Scene::default();
    let line = |from, to, width, color| Line {
        from,
        to,
        width,
        color,
    };
    scene.push_line(line(
        [4.25, 12.25],
        [56.25, 12.25],
        3.0,
        Rgba(255, 220, 40, 255),
    ));
    scene.push_line(line(
        [20.25, 20.25],
        [20.25, 56.25],
        4.0,
        Rgba(40, 220, 255, 255),
    ));
    scene.push_line(line(
        [28.0, 20.0],
        [58.0, 54.0],
        5.0,
        Rgba(255, 80, 160, 200),
    ));
    // A width below one pixel: its edges are 0.375 and 0.125 px from the centre lines.
    scene.push_line(line(
        [4.25, 60.25],
        [40.25, 60.25],
        0.75,
        Rgba(255, 255, 255, 255),
    ));
    assert_kind_within_bound("lines", &scene, CLEAR, 64);
}

/// A grey glyph of `uv` mapped over `bounds`.
fn glyph(bounds: Rect, uv: Rect, color: Rgba) -> Glyph {
    Glyph { bounds, uv, color }
}

#[test]
fn nearest_glyphs_match_the_reference() {
    let mut scene = Scene::default();
    // Each glyph's bounds have the size of its source, so the sampler reads the nearest texel.
    let source = |x, y, w, h| rect(x, y, w, h);
    let white = Rgba(255, 255, 255, 255);
    scene.push_glyph(glyph(
        rect(4.0, 4.0, 8.0, 8.0),
        source(0.0, 0.0, 8.0, 8.0),
        white,
    ));
    scene.push_glyph(glyph(
        rect(16.0, 4.0, 8.0, 8.0),
        source(0.0, 0.0, 8.0, 8.0),
        Rgba(255, 128, 0, 255),
    ));
    scene.push_glyph(glyph(
        rect(28.0, 4.0, 4.0, 4.0),
        source(2.0, 2.0, 4.0, 4.0),
        Rgba(0, 255, 0, 255),
    ));
    scene.push_glyph(glyph(
        rect(36.0, 4.0, 4.0, 8.0),
        source(1.0, 0.0, 4.0, 8.0),
        Rgba(255, 0, 255, 255),
    ));
    scene.push_glyph(glyph(
        rect(4.0, 20.0, 8.0, 8.0),
        source(0.0, 0.0, 8.0, 8.0),
        Rgba(255, 255, 255, 128),
    ));
    assert_kind_within_bound("nearest glyphs", &scene, CLEAR, 64);
}

#[test]
fn scaled_glyphs_match_the_reference() {
    let mut scene = Scene::default();
    let whole = rect(0.0, 0.0, 8.0, 8.0);
    let white = Rgba(255, 255, 255, 255);
    // Bounds at 1.5 and 2 times the source size: the linear sampler reads them.
    scene.push_glyph(glyph(rect(4.0, 4.0, 12.0, 12.0), whole, white));
    scene.push_glyph(glyph(
        rect(24.0, 4.0, 16.0, 16.0),
        whole,
        Rgba(255, 255, 0, 255),
    ));
    scene.push_glyph(glyph(
        rect(4.0, 24.0, 6.0, 6.0),
        rect(2.0, 2.0, 4.0, 4.0),
        Rgba(0, 255, 255, 255),
    ));
    scene.push_glyph(glyph(
        rect(16.0, 28.0, 8.0, 8.0),
        rect(2.0, 2.0, 4.0, 4.0),
        Rgba(255, 128, 128, 200),
    ));
    assert_kind_within_bound("scaled glyphs", &scene, CLEAR, 64);
}

#[test]
fn color_glyphs_match_the_reference() {
    let mut scene = Scene::default();
    let color = |bounds, uv, opacity| ColorGlyph {
        bounds,
        uv,
        opacity,
    };
    let whole = rect(0.0, 0.0, 8.0, 8.0);
    scene.push_color_glyph(color(rect(4.0, 4.0, 8.0, 8.0), whole, 255));
    scene.push_color_glyph(color(rect(16.0, 4.0, 8.0, 8.0), whole, 128));
    scene.push_color_glyph(color(
        rect(28.0, 4.0, 4.0, 4.0),
        rect(2.0, 2.0, 4.0, 4.0),
        255,
    ));
    scene.push_color_glyph(color(rect(4.0, 20.0, 12.0, 12.0), whole, 255));
    scene.push_color_glyph(color(rect(24.0, 20.0, 16.0, 16.0), whole, 128));
    assert_kind_within_bound("colour glyphs", &scene, CLEAR, 64);
}

/// The outline of a glass surface at 2 px a dp: a black shape with a soft edge of 0.35 px, one
/// pixel past the sides and half a pixel past the top and the bottom, square and round.
#[test]
fn outlines_match_the_reference() {
    let mut scene = Scene::default();
    for (x, radius) in [(4.0, 0.0), (36.0, 10.75)] {
        scene.push_shadow(Shadow {
            bounds: rect(x - 1.0, 7.5, 24.0, 41.0),
            radius,
            blur: 0.35,
            color: Rgba(0, 0, 0, 230),
        });
    }
    assert_kind_within_bound("outlines", &scene, Rgba(255, 255, 255, 255), 64);
}

/// One of every kind inside a 48 by 48 cell at `(x, y)`, on whole pixels or quarters.
fn push_every_kind(scene: &mut Scene, x: f32, y: f32) {
    let whole = rect(0.0, 0.0, 8.0, 8.0);
    scene.push_quad(rounded(
        rect(x + 2.0, y + 2.0, 16.0, 16.0),
        [4.0; 4],
        Rgba(200, 40, 40, 255),
        1.0,
        Rgba(255, 255, 255, 255),
    ));
    scene.push_shadow(Shadow {
        bounds: rect(x + 24.0, y + 4.0, 12.0, 12.0),
        radius: 2.0,
        blur: 2.0,
        color: Rgba(0, 0, 0, 160),
    });
    // `has_edge_tie` does not read lines. This line is slanted, so no edge of it lies along a
    // pixel-centre line.
    scene.push_line(Line {
        from: [x + 2.25, y + 24.25],
        to: [x + 40.25, y + 28.25],
        width: 3.0,
        color: Rgba(40, 200, 40, 255),
    });
    scene.push_glyph(glyph(
        rect(x + 2.0, y + 34.0, 8.0, 8.0),
        whole,
        Rgba(255, 255, 255, 255),
    ));
    scene.push_glyph(glyph(
        rect(x + 14.0, y + 32.0, 12.0, 12.0),
        whole,
        Rgba(255, 255, 0, 255),
    ));
    scene.push_color_glyph(ColorGlyph {
        bounds: rect(x + 30.0, y + 32.0, 12.0, 12.0),
        uv: whole,
        opacity: 255,
    });
}

#[test]
fn clipped_primitives_match_the_reference() {
    let mut scene = Scene::default();
    // A clip with fractional edges that cuts through every kind, and a nested clip inside it.
    scene.push_clip(rect(8.25, 6.25, 40.5, 40.5));
    push_every_kind(&mut scene, 0.0, 0.0);
    scene.push_clip(rect(24.75, 24.25, 20.5, 16.5));
    push_every_kind(&mut scene, 16.0, 8.0);
    scene.pop_clip();
    scene.pop_clip();
    assert_kind_within_bound("clipped primitives", &scene, CLEAR, 64);
}

#[test]
fn darkened_primitives_match_the_reference() {
    let mut scene = Scene::default();
    scene.set_darken(0.3);
    push_every_kind(&mut scene, 0.0, 0.0);
    scene.set_darken(0.0);
    push_every_kind(&mut scene, 48.0, 0.0);
    assert_kind_within_bound("darkened primitives", &scene, Rgba(200, 180, 160, 255), 96);
}
