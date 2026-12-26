//! The opaque path's two orderings through the reference: the frame `pack_split` packs, drawn
//! with depth and in runs, equals stage 1's painter's order byte for byte, and the writes that
//! pass A's interiors hide are counted.

use super::*;
use crate::backend::TextureSlot;
use crate::pack::opaque::{FrameOrdering, MAX_DEPTH_SEQUENCE, frame_ordering};
use crate::scene::{Kind, Picture, Shadow};
use crate::testing::reference::depth_buffer::{DepthRounding, DepthTest};
use crate::testing::reference::fuzz::{SplitMix64, generate};
use crate::testing::reference::ordered::{
    Ordered, PackedFrame, render_altered, render_ordered, render_ordered_with,
};

const SURFACE: Size = Size { w: 128, h: 128 };
const CLEAR: Rgba = Rgba(16, 20, 30, 255);
/// The bytes the clear writes (an opaque colour encodes to itself).
const CLEAR_BYTES: [u8; 4] = [16, 20, 30, 255];
const MODES: [FrameOrdering; 2] = [FrameOrdering::Depth, FrameOrdering::Runs];

/// Both atlases with an 8 texel side: a grey atlas of one coverage and a colour atlas of one
/// colour, so a glyph over black shows its coverage.
fn glyph_atlases() -> ReferenceAtlases {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::Resize(8),
        TextureUpload::region(Atlas::Grey, 0, 0, 8, 8, vec![200; 64]),
        TextureUpload::region(Atlas::Color, 0, 0, 8, 8, [90, 160, 220, 255].repeat(64)),
    ]);
    atlases
}

/// What stage 1 draws: the clamped routing in painter's order.
fn painter(scene: &Scene, surface: Size, atlases: &ReferenceAtlases) -> Image {
    render_clamped(scene, CLEAR, surface, atlases).image
}

/// `scene` drawn in `ordering` on `surface`, after checking it equals painter's order.
fn ordered_like_painter(
    scene: &Scene,
    surface: Size,
    atlases: &ReferenceAtlases,
    ordering: FrameOrdering,
) -> Ordered {
    let ordered = render_ordered(scene, CLEAR, surface, atlases, ordering);
    let diff = compare_rgba(
        &painter(scene, surface, atlases).pixels,
        &ordered.image.pixels,
        surface.w,
    );
    assert_eq!(diff.differing_pixels, 0, "{ordering:?}: {diff:?}");
    ordered
}

/// A page, a card with a shadow, a border and a corner radius, text and a line on the card, a
/// translucent scrim, and a dialog panel over the scrim with a colour glyph on it.
fn layered_scene() -> Scene {
    let mut s = Scene::default();
    s.push_quad(quad(rect(0.0, 0.0, 128.0, 128.0), Rgba(238, 238, 242, 255)));
    s.push_shadow(Shadow {
        bounds: rect(10.5, 14.25, 70.0, 44.0),
        radius: 8.0,
        blur: 6.0,
        color: Rgba(0, 0, 0, 110),
    });
    s.push_quad(Quad {
        bounds: rect(8.5, 10.25, 70.0, 44.0),
        radii: [8.0; 4],
        fill: Rgba(252, 252, 255, 255),
        border_width: 1.5,
        border: Rgba(110, 120, 140, 255),
    });
    s.push_line(Line {
        from: [14.0, 30.0],
        to: [70.0, 34.5],
        width: 2.0,
        color: Rgba(200, 60, 60, 255),
    });
    s.push_glyph(Glyph {
        bounds: rect(20.0, 16.0, 16.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        color: Rgba(10, 10, 10, 255),
    });
    s.push_quad(quad(rect(0.0, 0.0, 128.0, 128.0), Rgba(0, 0, 0, 120)));
    s.push_quad(Quad {
        bounds: rect(30.25, 40.5, 80.0, 70.0),
        radii: [10.0, 10.0, 4.0, 4.0],
        fill: Rgba(255, 255, 255, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    s.push_color_glyph(ColorGlyph {
        bounds: rect(50.0, 60.0, 20.0, 20.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        opacity: 255,
    });
    s
}

#[test]
fn depth_and_painter_images_are_equal() {
    let atlases = glyph_atlases();
    let ordered = ordered_like_painter(&layered_scene(), SURFACE, &atlases, FrameOrdering::Depth);
    // The page, the card and the panel have interiors: the cut is real.
    assert_eq!(ordered.interiors, 3);
    assert!(ordered.hidden_under_interiors > 0, "the panel hides work");
    assert_eq!(ordered.pass_a_overwrites, 0, "pass A writes a pixel once");
}

/// A picture of slot 0 over `bounds`.
fn picture_at(bounds: Rect) -> Picture {
    Picture {
        bounds,
        uv: rect(0.0, 0.0, 8.0, 8.0),
        radii: [2.0; 4],
        opacity: 255,
        texture: TextureSlot::new(0),
        generation: 1,
        opaque: true,
        secret: false,
    }
}

/// [`layered_scene`] with pictures between its kinds: over the page, under the card's line and
/// text, between the scrim and the panel, and over everything.
fn layered_scene_with_pictures() -> Scene {
    let mut s = Scene::default();
    s.push_quad(quad(rect(0.0, 0.0, 128.0, 128.0), Rgba(238, 238, 242, 255)));
    s.push_picture(picture_at(rect(90.0, 4.0, 30.0, 30.0)));
    s.push_shadow(Shadow {
        bounds: rect(10.5, 14.25, 70.0, 44.0),
        radius: 8.0,
        blur: 6.0,
        color: Rgba(0, 0, 0, 110),
    });
    s.push_quad(Quad {
        bounds: rect(8.5, 10.25, 70.0, 44.0),
        radii: [8.0; 4],
        fill: Rgba(252, 252, 255, 255),
        border_width: 1.5,
        border: Rgba(110, 120, 140, 255),
    });
    s.push_picture(picture_at(rect(12.0, 12.0, 60.0, 30.0)));
    s.push_line(Line {
        from: [14.0, 30.0],
        to: [70.0, 34.5],
        width: 2.0,
        color: Rgba(200, 60, 60, 255),
    });
    s.push_glyph(Glyph {
        bounds: rect(20.0, 16.0, 16.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        color: Rgba(10, 10, 10, 255),
    });
    s.push_picture(picture_at(rect(16.0, 14.0, 30.0, 20.0)));
    s.push_quad(quad(rect(0.0, 0.0, 128.0, 128.0), Rgba(0, 0, 0, 120)));
    s.push_picture(picture_at(rect(20.0, 90.0, 20.0, 20.0)));
    s.push_quad(Quad {
        bounds: rect(30.25, 40.5, 80.0, 70.0),
        radii: [10.0, 10.0, 4.0, 4.0],
        fill: Rgba(255, 255, 255, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    s.push_color_glyph(ColorGlyph {
        bounds: rect(50.0, 60.0, 20.0, 20.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        opacity: 255,
    });
    s.push_picture(picture_at(rect(40.0, 50.0, 60.0, 40.0)));
    s
}

#[test]
fn pictures_without_textures_change_no_pixel() {
    // The atlases hold no picture texture, so the pictures draw nothing: in both orderings the
    // frame with pictures between its kinds is the frame without them, though each picture takes
    // a paint-order number and moves the numbers after it, and the packer's numbers match the
    // recorder's (the ordered render checks each, and panics on a difference).
    let atlases = glyph_atlases();
    let with = layered_scene_with_pictures();
    let pictures = with
        .batches()
        .iter()
        .filter(|b| b.kind == Kind::Picture)
        .count();
    assert!(
        pictures >= 3,
        "pictures between the kinds: {pictures} batches"
    );
    for ordering in MODES {
        let plain = ordered_like_painter(&layered_scene(), SURFACE, &atlases, ordering);
        let pictured = ordered_like_painter(&with, SURFACE, &atlases, ordering);
        let diff = compare_rgba(&plain.image.pixels, &pictured.image.pixels, SURFACE.w);
        assert_eq!(diff.differing_pixels, 0, "{ordering:?}: {diff:?}");
        assert_eq!(plain.interiors, pictured.interiors, "{ordering:?}");
    }
}

/// [`layered_scene`] with glass surfaces between its kinds: over the page, under the card's
/// line and text, over the scrim and half under the panel, and on the panel half under a badge; or
/// with `as_glass` false with each one's fallback quad in its place. The badge has an interior and
/// meets no strip of the panel, so only the glass between them ends the panel's run.
fn layered_scene_with_glass(as_glass: bool) -> Scene {
    use crate::test_support::{glass_at, push_glass_or_quad};
    let mut s = Scene::default();
    s.push_quad(quad(rect(0.0, 0.0, 128.0, 128.0), Rgba(238, 238, 242, 255)));
    push_glass_or_quad(&mut s, glass_at(rect(90.0, 4.0, 30.0, 30.0)), as_glass);
    s.push_shadow(Shadow {
        bounds: rect(10.5, 14.25, 70.0, 44.0),
        radius: 8.0,
        blur: 6.0,
        color: Rgba(0, 0, 0, 110),
    });
    s.push_quad(Quad {
        bounds: rect(8.5, 10.25, 70.0, 44.0),
        radii: [8.0; 4],
        fill: Rgba(252, 252, 255, 255),
        border_width: 1.5,
        border: Rgba(110, 120, 140, 255),
    });
    push_glass_or_quad(&mut s, glass_at(rect(12.0, 12.0, 60.0, 30.0)), as_glass);
    s.push_line(Line {
        from: [14.0, 30.0],
        to: [70.0, 34.5],
        width: 2.0,
        color: Rgba(200, 60, 60, 255),
    });
    s.push_glyph(Glyph {
        bounds: rect(20.0, 16.0, 16.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        color: Rgba(10, 10, 10, 255),
    });
    s.push_quad(quad(rect(0.0, 0.0, 128.0, 128.0), Rgba(0, 0, 0, 120)));
    push_glass_or_quad(&mut s, glass_at(rect(16.0, 14.0, 40.0, 44.0)), as_glass);
    s.push_quad(Quad {
        bounds: rect(30.25, 40.5, 80.0, 70.0),
        radii: [10.0, 10.0, 4.0, 4.0],
        fill: Rgba(255, 255, 255, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    push_glass_or_quad(&mut s, glass_at(rect(56.0, 66.0, 44.0, 26.0)), as_glass);
    s.push_quad(quad(rect(68.0, 72.0, 28.0, 28.0), Rgba(200, 40, 60, 255)));
    s.push_color_glyph(ColorGlyph {
        bounds: rect(50.0, 60.0, 20.0, 20.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        opacity: 255,
    });
    s
}

#[test]
fn glass_draws_its_fallback_quad() {
    // In every routing and both orderings the frame with glass is the frame with each surface's
    // fallback quad in its place. The ordered render also checks the packer's numbers against the
    // recorder's, and panics on a difference.
    use crate::test_support::glass_page;
    let atlases = glyph_atlases();
    let pairs = [
        (
            "between glyphs",
            layered_scene_with_glass(true),
            layered_scene_with_glass(false),
        ),
        ("page", glass_page(true), glass_page(false)),
    ];
    for (name, with, twin) in &pairs {
        let batches = with.batches();
        let glass = batches.iter().filter(|b| b.kind == Kind::Glass).count();
        assert!(glass >= 2, "{name}: {glass} glass batches");
        let same = |routing: &str, draw: &dyn Fn(&Scene) -> Image| {
            let (a, b) = (draw(with), draw(twin));
            assert_eq!(
                fnv1a_64(&a.pixels),
                fnv1a_64(&b.pixels),
                "{name}, {routing}: {:?}",
                compare_rgba(&a.pixels, &b.pixels, SURFACE.w)
            );
        };
        for coordinates in [Coordinates::Position, Coordinates::Interpolated] {
            same(&format!("{coordinates:?}"), &|s| {
                render_with(s, CLEAR, SURFACE, &atlases, coordinates).image
            });
        }
        same("clamped", &|s| painter(s, SURFACE, &atlases));
        for ordering in MODES {
            same(&format!("{ordering:?}"), &|s| {
                ordered_like_painter(s, SURFACE, &atlases, ordering).image
            });
        }
    }
}

#[test]
fn runs_and_painter_images_are_equal() {
    let atlases = glyph_atlases();
    let ordered = ordered_like_painter(&layered_scene(), SURFACE, &atlases, FrameOrdering::Runs);
    assert_eq!(ordered.interiors, 3);
    assert!(
        ordered.runs >= 2,
        "the panel's interior ends the card's run"
    );
    assert_eq!(ordered.hidden_under_interiors, 0, "runs remove no work");
}

/// Two quads of 60 by 60 px on a 128 px surface, the second over the first (each has an
/// interior): `under` first, then `over`.
fn two_quads(under: Rgba, over: Rgba) -> Scene {
    let mut s = Scene::default();
    s.push_quad(quad(rect(20.0, 20.0, 60.0, 60.0), under));
    s.push_quad(quad(rect(40.0, 40.0, 60.0, 60.0), over));
    s
}

#[test]
fn a_blend_after_an_opaque_quad_shows() {
    let white = Rgba(255, 255, 255, 255);
    let blue = Rgba(0, 0, 255, 128);
    let scene = two_quads(white, blue);
    for ordering in MODES {
        let ordered = ordered_like_painter(&scene, SURFACE, &ReferenceAtlases::new(), ordering);
        // Inside both quads the blue blends over white: not the white interior alone, and not
        // blue alone.
        let both = ordered.image.pixel(60, 60);
        assert_ne!(
            both,
            [255, 255, 255, 255],
            "{ordering:?}: the blend is missing"
        );
        assert_ne!(both[..3], [0, 0, 255], "{ordering:?}: the white is missing");
        assert_eq!(both[3], 255, "{ordering:?}");
        // Outside the blue the white interior shows; outside both, the clear.
        assert_eq!(
            ordered.image.pixel(30, 30),
            [255, 255, 255, 255],
            "{ordering:?}"
        );
        assert_eq!(ordered.image.pixel(2, 2), CLEAR_BYTES, "{ordering:?}");
    }
}

#[test]
fn a_blend_under_a_later_interior_is_hidden() {
    let blue = Rgba(0, 0, 255, 128);
    let white = Rgba(255, 255, 255, 255);
    // The blue quad lies wholly under the white one's interior (columns and rows 21 to 107 inclusive):
    // nothing of it shows, and its 40 by 40 writes are hidden.
    let mut s = Scene::default();
    s.push_quad(quad(rect(40.0, 40.0, 40.0, 40.0), blue));
    s.push_quad(quad(rect(20.0, 20.0, 89.0, 89.0), white));
    for ordering in MODES {
        let ordered = ordered_like_painter(&s, SURFACE, &ReferenceAtlases::new(), ordering);
        assert_eq!(
            ordered.image.pixel(60, 60),
            [255, 255, 255, 255],
            "{ordering:?}"
        );
        let hidden = if ordering == FrameOrdering::Depth {
            1_600
        } else {
            0
        };
        assert_eq!(ordered.hidden_under_interiors, hidden, "{ordering:?}");
        // The white quad's ring of strips (89 x 89 less 87 x 87 px) passes pass B's test in
        // depth; the blue quad's writes all fail it. Runs have no pass B.
        let passed = if ordering == FrameOrdering::Depth {
            352
        } else {
            0
        };
        assert_eq!(ordered.pass_b_passed, passed, "{ordering:?}");
    }
    // Partly under the interior: the blue quad's columns 100 to 127 (it reaches past the surface)
    // lie under the interior's columns 21 to 107 inclusive, and its rows 20 to 59 under the interior's
    // rows from 21: 8 columns of 39 rows are hidden. The rest of its writes are drawn.
    let mut s = Scene::default();
    s.push_quad(quad(rect(100.0, 20.0, 40.0, 40.0), blue));
    s.push_quad(quad(rect(20.0, 20.0, 89.0, 89.0), white));
    let ordered = ordered_like_painter(&s, SURFACE, &ReferenceAtlases::new(), FrameOrdering::Depth);
    assert_eq!(ordered.hidden_under_interiors, 8 * 39);
    // The blue quad's 28 x 40 writes split into 312 hidden and the rest passed, and the white
    // ring's 352 passed too: a precise query counts the passes.
    assert_eq!(ordered.pass_b_passed, 28 * 40 - 8 * 39 + 352);
    assert_ne!(
        ordered.image.pixel(120, 40),
        CLEAR_BYTES,
        "the blue shows past the interior"
    );
}

/// Eight quads, each over the one before and offset by a fraction of a pixel, every third one
/// translucent: each one's strips lie under the next one's interior and its interior under later
/// strips.
fn staircase() -> Scene {
    let mut s = Scene::default();
    for i in 0..8_u8 {
        let at = 6.0 + 9.5 * f32::from(i);
        let alpha = if i % 3 == 2 { 140 } else { 255 };
        let fill = Rgba(40 + 25 * i, 200 - 20 * i, 90 + 10 * i, alpha);
        s.push_quad(quad(rect(at, at * 0.8 + 3.25, 60.0, 50.0), fill));
    }
    s
}

#[test]
fn overlapping_quads_keep_order_in_both_modes() {
    let scene = staircase();
    let depth = ordered_like_painter(
        &scene,
        SURFACE,
        &ReferenceAtlases::new(),
        FrameOrdering::Depth,
    );
    let runs = ordered_like_painter(
        &scene,
        SURFACE,
        &ReferenceAtlases::new(),
        FrameOrdering::Runs,
    );
    assert_eq!(depth.interiors, 6, "the two translucent quads have none");
    assert_eq!(runs.interiors, 6);
    // Each interior overlaps the strips of the quad before it, so the runs end often.
    assert!(runs.runs >= 5, "{} runs", runs.runs);
    // Front to back: a pixel's first interior write is the one that stays, so no pixel of pass A
    // is written twice. Back to front writes the staircase's overlaps again and again.
    assert_eq!(depth.pass_a_overwrites, 0);
    assert!(depth.hidden_under_interiors > 0);
}

/// A page, a card on it and a chip on the card, all opaque and each clear of the strips of the
/// ones under it: one run whose three interiors lie one inside the next.
fn nested_quads() -> Scene {
    let mut s = Scene::default();
    s.push_quad(quad(rect(5.0, 5.0, 118.0, 118.0), Rgba(230, 60, 60, 255)));
    s.push_quad(quad(rect(20.0, 20.0, 80.0, 80.0), Rgba(60, 200, 90, 255)));
    s.push_quad(quad(rect(40.0, 40.0, 30.0, 30.0), Rgba(60, 90, 230, 255)));
    s
}

#[test]
fn nested_interiors_draw_in_paint_order() {
    let scene = nested_quads();
    let runs = ordered_like_painter(
        &scene,
        SURFACE,
        &ReferenceAtlases::new(),
        FrameOrdering::Runs,
    );
    assert_eq!((runs.interiors, runs.runs), (3, 1));
    // The chip is on top: the last interior of the run draws last.
    assert_eq!(runs.image.pixel(50, 50), [60, 90, 230, 255], "the chip's");
    let depth = ordered_like_painter(
        &scene,
        SURFACE,
        &ReferenceAtlases::new(),
        FrameOrdering::Depth,
    );
    assert_eq!(depth.pass_a_overwrites, 0);
}

/// `count` quads of 3 by 3 px with some bigger ones, in one layer, ending with a card over a
/// shadow: more numbers than `MAX_DEPTH_SEQUENCE`.
fn overflow_scene(count: u32) -> Scene {
    let mut rng = SplitMix64::new(77);
    let mut s = Scene::default();
    for i in 0..count {
        let side = if i % 10 == 0 { 24.0 } else { 3.0 };
        let (x, y) = ((rng.next_u64() % 100) as f32, (rng.next_u64() % 100) as f32);
        let alpha = if rng.next_u64().is_multiple_of(3) {
            120
        } else {
            255
        };
        let fill = Rgba(rng.next_u64() as u8, rng.next_u64() as u8, 90, alpha);
        s.push_quad(quad(rect(x, y, side, side), fill));
    }
    s
}

#[test]
fn the_overflow_frame_matches_painter_order() {
    let mut scene = overflow_scene(MAX_DEPTH_SEQUENCE + 1);
    assert_eq!(frame_ordering(&scene), FrameOrdering::Runs);
    // A card over a shadow at the end: with no depth nothing is hidden, so the shadow shows
    // under the card's strips and nothing is removed.
    scene.push_shadow(Shadow {
        bounds: rect(10.0, 10.0, 40.0, 40.0),
        radius: 4.0,
        blur: 4.0,
        color: Rgba(0, 0, 0, 200),
    });
    scene.push_quad(quad(rect(8.0, 8.0, 44.0, 44.0), Rgba(255, 255, 255, 255)));
    let ordered = ordered_like_painter(
        &scene,
        SURFACE,
        &ReferenceAtlases::new(),
        FrameOrdering::Runs,
    );
    assert!(ordered.interiors > 100, "{} interiors", ordered.interiors);
    assert_eq!(ordered.hidden_under_interiors, 0);
}

#[test]
fn the_hidden_count_covers_interiors_only() {
    let atlases = ReferenceAtlases::new();
    let translucent = Rgba(200, 0, 0, 100);
    let opaque = Rgba(250, 250, 250, 255);
    let mut s = Scene::default();
    // A translucent quad under the big card's interior (columns and rows 11 to 108).
    s.push_quad(quad(rect(20.0, 20.0, 40.0, 40.0), translucent));
    s.push_quad(quad(rect(10.0, 10.0, 100.0, 100.0), opaque));
    // A translucent quad clear of the card, and an opaque 12 by 10 quad over it: 120 px is
    // under the 256 px of an interior, so that quad is drawn whole and hides nothing here,
    // though it covers the translucent quad's writes.
    s.push_quad(quad(rect(112.0, 10.0, 12.0, 10.0), translucent));
    s.push_quad(quad(rect(112.0, 10.0, 12.0, 10.0), opaque));
    let ordered = ordered_like_painter(&s, SURFACE, &atlases, FrameOrdering::Depth);
    assert_eq!(ordered.hidden_under_interiors, 1_600);
    // Counted from every later opaque write, the same scene hides at least the small quad's 120.
    let all = render_clamped(&s, CLEAR, SURFACE, &atlases).hidden_writes;
    assert!(
        all >= ordered.hidden_under_interiors + 120,
        "{all} against {}",
        ordered.hidden_under_interiors
    );
}

#[test]
fn floor_and_ceil_depth_keep_the_images() {
    // Vulkan rounds a depth to one of the two nearest steps; the order holds under floor and
    // ceil too, as under round-to-nearest.
    let atlases = glyph_atlases();
    for rounding in [DepthRounding::Floor, DepthRounding::Ceil] {
        let scenes = [layered_scene(), staircase()];
        for scene in &scenes {
            let ordered = render_ordered_with(
                scene,
                CLEAR,
                SURFACE,
                &atlases,
                FrameOrdering::Depth,
                rounding,
            );
            let diff = compare_rgba(
                &painter(scene, SURFACE, &atlases).pixels,
                &ordered.image.pixels,
                SURFACE.w,
            );
            assert_eq!(diff.differing_pixels, 0, "{rounding:?}: {diff:?}");
        }
        // Without the clear-colour rule, so the page backgrounds that have interiors are drawn.
        let mut with_interior = 0;
        for seed in 0..300 {
            let case = generate(seed, false);
            let ordered = render_ordered_with(
                &case.scene,
                case.clear,
                crate::testing::reference::fuzz::SURFACE,
                &case.atlases,
                FrameOrdering::Depth,
                rounding,
            );
            assert!(
                ordered.image == case.render_clamped(),
                "{rounding:?}, seed {seed}"
            );
            with_interior += usize::from(ordered.interiors > 0);
        }
        // The first 300 seeds hold 65 scenes with an interior.
        assert!(with_interior >= 30, "{rounding:?}: {with_interior} scenes");
    }
}

#[test]
fn glyphs_of_one_batch_overlap_in_depth_mode() {
    // A batch of glyphs shares one number, and pass B writes no depth, so the second glyph
    // draws over the first. A pass B that wrote depth would reject it at equal depth.
    let mut s = Scene::default();
    for x in [20.0, 26.0] {
        s.push_glyph(Glyph {
            bounds: rect(x, 20.0, 16.0, 16.0),
            uv: rect(0.0, 0.0, 8.0, 8.0),
            color: Rgba(255, 255, 255, 255),
        });
    }
    let atlases = glyph_atlases();
    let ordered = ordered_like_painter(&s, SURFACE, &atlases, FrameOrdering::Depth);
    // Where they overlap the coverage 200/255 is applied twice: brighter than one glyph alone.
    let once = ordered.image.pixel(22, 30);
    let twice = ordered.image.pixel(30, 30);
    assert!(twice[0] > once[0], "{twice:?} against {once:?}");
}

#[test]
fn equal_depth_fails_the_test() {
    // The test is LESS: a depth equal to the stored one is rejected. Only a stored interior's
    // depth can equal a later write's (pass B stores none), so a pass B write at the interior's
    // own number is hidden.
    let mut depth = DepthTest::new(Size { w: 2, h: 1 }, DepthRounding::Nearest);
    depth.begin_pass_a();
    depth.set_depth(0.5);
    assert!(depth.admits(0, 0), "the clear is 1.0");
    assert!(!depth.admits(0, 0), "an equal depth fails");
    depth.set_depth(0.4);
    assert!(depth.admits(0, 0), "a nearer depth passes");
    assert_eq!(depth.overwrites(), 1);
    depth.begin_pass_b();
    depth.set_depth(0.4);
    assert!(
        !depth.admits(0, 0),
        "pass B at the interior's depth is hidden"
    );
    assert_eq!(depth.hidden(), 1);
    depth.set_depth(0.3);
    assert!(depth.admits(0, 0), "a later primitive shows");
    assert!(depth.admits(1, 0), "the clear passes");
    assert_eq!(depth.hidden(), 1, "a pass B write stores no depth");
    assert_eq!(depth.passed(), 2);
}

/// The 128 px surface's left half and right half as clips, which split any line's fragments
/// between them by pixel centre.
fn line_in_clip(clip: Rect) -> Scene {
    let mut s = Scene::default();
    s.push_clip(clip);
    s.push_line(Line {
        from: [10.0, 20.0],
        to: [118.0, 90.0],
        width: 6.0,
        color: Rgba(255, 255, 255, 255),
    });
    s
}

#[test]
fn a_clipped_line_counts_the_fragments_it_keeps() {
    // The clip-tested line shader discards the fragments outside its clip, and a discarded
    // fragment is neither hidden nor passed. The line crosses the middle, so it is clip-tested:
    // the halves' counts add up to the whole line's and each is part of it.
    let atlases = ReferenceAtlases::new();
    let count = |clip| {
        let ordered = render_ordered(
            &line_in_clip(clip),
            CLEAR,
            SURFACE,
            &atlases,
            FrameOrdering::Depth,
        );
        (ordered.pass_b_passed, ordered.hidden_under_interiors)
    };
    let whole = count(rect(0.0, 0.0, 128.0, 128.0));
    let left = count(rect(0.0, 0.0, 64.0, 128.0));
    let right = count(rect(64.0, 0.0, 64.0, 128.0));
    assert!(left.0 > 0 && right.0 > 0, "{left:?} {right:?}");
    assert_eq!(left.0 + right.0, whole.0);
    assert_eq!(
        (left.1, right.1, whole.1),
        (0, 0, 0),
        "nothing hides a line"
    );
}

#[test]
fn transparent_writes_count_as_fragments() {
    // A fill of alpha 0 changes no pixel, but the shader runs for each of its 40 x 40 pixels:
    // under a later interior they are hidden writes, as a precise occlusion query would not
    // count them.
    let mut s = Scene::default();
    s.push_quad(quad(rect(40.0, 40.0, 40.0, 40.0), Rgba(255, 0, 0, 0)));
    s.push_quad(quad(rect(20.0, 20.0, 89.0, 89.0), Rgba(255, 255, 255, 255)));
    let ordered = ordered_like_painter(&s, SURFACE, &ReferenceAtlases::new(), FrameOrdering::Depth);
    assert_eq!(ordered.hidden_under_interiors, 1_600);
    // Not under an interior: they pass, all 1,600 of them.
    let mut s = Scene::default();
    s.push_quad(quad(rect(40.0, 40.0, 40.0, 40.0), Rgba(255, 0, 0, 0)));
    let ordered = ordered_like_painter(&s, SURFACE, &ReferenceAtlases::new(), FrameOrdering::Depth);
    assert_eq!(
        (ordered.hidden_under_interiors, ordered.pass_b_passed),
        (0, 1_600)
    );
}

/// The page of `nested_quads`, then the card and the chip in a layer of their own: two quad
/// batches, one run.
fn nested_quads_in_two_layers() -> Scene {
    let mut s = Scene::default();
    s.push_quad(quad(rect(5.0, 5.0, 118.0, 118.0), Rgba(230, 60, 60, 255)));
    s.new_layer();
    s.push_quad(quad(rect(20.0, 20.0, 80.0, 80.0), Rgba(60, 200, 90, 255)));
    s.push_quad(quad(rect(40.0, 40.0, 30.0, 30.0), Rgba(60, 90, 230, 255)));
    // A translucent quad clear of the strips, so the run goes on, and one that shows if the run
    // is drawn twice.
    s.push_quad(quad(rect(90.0, 90.0, 25.0, 25.0), Rgba(255, 255, 255, 128)));
    s
}

#[test]
fn a_run_spans_adjacent_quad_batches() {
    // Nothing of another kind lies between the two quad batches, so the run goes on. Both
    // orderings draw it at the batch it begins in, and the numbers run on into the second batch.
    let scene = nested_quads_in_two_layers();
    assert_eq!(scene.batches().len(), 2, "two quad batches");
    for ordering in MODES {
        let ordered = ordered_like_painter(&scene, SURFACE, &ReferenceAtlases::new(), ordering);
        assert_eq!(
            (ordered.runs, ordered.spanning_runs),
            (1, 1),
            "{ordering:?}"
        );
        assert_eq!(
            ordered.image.pixel(50, 50),
            [60, 90, 230, 255],
            "{ordering:?}"
        );
    }
}

/// `scene` packed, then changed by `alter`, and drawn with depth.
fn render_altered_in_depth(scene: &Scene, alter: impl FnOnce(&mut PackedFrame)) {
    let atlases = glyph_atlases();
    render_altered(scene, CLEAR, SURFACE, &atlases, FrameOrdering::Depth, alter);
}

/// A shadow under a quad batch with a line over it, and a card: every numbered kind.
fn numbered_scene() -> Scene {
    let mut s = Scene::default();
    s.push_shadow(Shadow {
        bounds: rect(12.0, 12.0, 60.0, 40.0),
        radius: 4.0,
        blur: 3.0,
        color: Rgba(0, 0, 0, 120),
    });
    s.push_quad(quad(rect(10.0, 10.0, 60.0, 40.0), Rgba(255, 255, 255, 255)));
    s.push_line(Line {
        from: [12.0, 30.0],
        to: [60.0, 34.0],
        width: 2.0,
        color: Rgba(200, 0, 0, 255),
    });
    s.push_quad(quad(rect(30.0, 30.0, 50.0, 50.0), Rgba(0, 200, 0, 255)));
    s
}

#[test]
#[should_panic(expected = "a write in depth mode follows set_depth")]
fn a_write_without_a_depth_panics() {
    let mut depth = DepthTest::new(Size { w: 1, h: 1 }, DepthRounding::Nearest);
    depth.admits(0, 0);
}

#[test]
fn an_unaltered_frame_passes_the_checks() {
    render_altered_in_depth(&numbered_scene(), |_| {});
}

#[test]
#[should_panic(expected = "interior Some(")]
fn an_interior_numbered_one_low_is_refused() {
    render_altered_in_depth(&numbered_scene(), |frame| frame.interiors[0].sequence -= 1);
}

#[test]
#[should_panic(expected = "the packer's number")]
fn a_shadow_with_a_wrong_number_is_refused() {
    render_altered_in_depth(&numbered_scene(), |frame| {
        frame.data.shadows[0].sequence += 1
    });
}

#[test]
#[should_panic(expected = "the packer's number")]
fn a_line_with_a_wrong_number_is_refused() {
    render_altered_in_depth(&numbered_scene(), |frame| frame.data.lines[0].sequence += 1);
}

#[test]
#[should_panic(expected = "quad piece")]
fn a_piece_with_a_wrong_number_is_refused() {
    // The last piece belongs to the second quad. One less is the line's number, which lies
    // between the two quads' numbers, so a range check over the quads' numbers would accept it.
    render_altered_in_depth(&numbered_scene(), |frame| {
        let last = frame.data.quads.len() - 1;
        frame.data.quads[last].sequence -= 1;
    });
}

#[test]
#[should_panic(expected = "interior Some(")]
fn an_opaque_array_in_paint_order_is_refused() {
    // Under depth the array is nearest first: in paint order the nearer interior comes last.
    render_altered_in_depth(&numbered_scene(), |frame| {
        let last = frame.interiors.len() - 1;
        frame.interiors.swap(0, last);
    });
}

#[test]
#[should_panic(expected = "a run's interiors and pieces are those of its quads")]
fn a_wrong_run_piece_range_is_refused() {
    render_altered_in_depth(&numbered_scene(), |frame| frame.runs[0].pieces.start += 1);
}

#[test]
#[should_panic(expected = "the opaque array's length")]
fn a_missing_interior_is_refused() {
    render_altered_in_depth(&numbered_scene(), |frame| {
        frame.interiors.pop();
    });
}

#[test]
#[should_panic(expected = "the packer's number")]
fn a_nonzero_number_in_runs_is_refused() {
    // Runs number nothing: the packer leaves every number 0.
    let atlases = glyph_atlases();
    let scene = numbered_scene();
    render_altered(
        &scene,
        CLEAR,
        SURFACE,
        &atlases,
        FrameOrdering::Runs,
        |frame| {
            frame.data.shadows[0].sequence = 1;
        },
    );
}
