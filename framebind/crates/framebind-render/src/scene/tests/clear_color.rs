//! A quad in the frame's clear colour with nothing under it changes no pixel and is not kept
//! ([`Scene::set_clear_color`]).

use super::*;
use crate::backend::{Atlas, TextureUpload};
use crate::geometry::Size;
use crate::identity::compare_rgba;
use crate::testing;
use crate::testing::reference::{Image, ReferenceAtlases, render};

/// The clear colour these tests set.
const BASE: Rgba = Rgba(14, 14, 18, 255);
const SCREEN: Rect = rect(0.0, 0.0, 100.0, 200.0);
/// The surface `SCREEN` covers, in px.
const SURFACE: Size = Size { w: 100, h: 200 };

fn base_quad(bounds: Rect) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill: BASE,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    }
}

fn based() -> Scene {
    let mut s = Scene::default();
    s.set_clear_color(BASE);
    s
}

#[test]
fn a_clear_coloured_quad_over_nothing_is_dropped() {
    let mut s = based();
    s.push_quad(base_quad(SCREEN));
    // The next one lies over the first, which was never drawn: still nothing under it.
    s.push_quad(base_quad(rect(0.0, 10.0, 100.0, 50.0)));
    // Rounded corners and a fractional edge show the clear colour there too.
    s.push_quad(Quad {
        radii: [8.0; 4],
        ..base_quad(rect(0.5, 20.25, 50.3, 40.7))
    });
    assert_eq!(s.instance_counts(), [0; 7]);
    assert!(s.batches().is_empty());
}

#[test]
fn clear_coloured_quad_over_content_is_kept() {
    let earlier: [fn(&mut Scene); 5] = [
        |s| s.push_quad(quad_at(rect(10.0, 10.0, 5.0, 5.0))),
        |s| s.push_glyph(glyph_at(rect(10.0, 10.0, 5.0, 5.0))),
        |s| s.push_color_glyph(color_glyph_at(rect(10.0, 10.0, 5.0, 5.0))),
        |s| {
            s.push_line(Line {
                from: [10.0, 10.0],
                to: [20.0, 10.0],
                width: 2.0,
                color: C,
            })
        },
        // Its rectangle lies left of the quad; its blur (3 sigma = 6 px) reaches into it.
        |s| s.push_shadow(full_shadow_at(rect(-10.0, 10.0, 6.0, 5.0), 2.0)),
    ];
    for (i, push) in earlier.into_iter().enumerate() {
        let mut s = based();
        push(&mut s);
        s.push_quad(base_quad(SCREEN));
        assert_eq!(
            testing::instances(&s).quads.len(),
            1 + usize::from(i == 0),
            "case {i}"
        );
        assert_eq!(
            testing::instances(&s).quads.last().map(|q| q.fill),
            Some(to_linear_premul(BASE))
        );
    }
}

#[test]
fn content_beside_or_clipped_does_not_keep_it() {
    // Touching the quad's top edge only: no pixel in common.
    let mut s = based();
    s.push_quad(quad_at(rect(0.0, 0.0, 100.0, 20.0)));
    s.push_quad(base_quad(rect(0.0, 20.0, 100.0, 180.0)));
    assert_eq!(testing::instances(&s).quads.len(), 1);
    // Mostly where the quad goes, but only its part inside the clip is drawn.
    let mut s = based();
    s.push_clip(rect(0.0, 0.0, 10.0, 10.0));
    s.push_quad(quad_at(rect(0.0, 0.0, 100.0, 100.0)));
    s.pop_clip();
    s.push_quad(base_quad(rect(20.0, 20.0, 80.0, 180.0)));
    assert_eq!(testing::instances(&s).quads.len(), 1);
    assert!(
        testing::instances(&s)
            .quads
            .iter()
            .all(|q| q.fill != to_linear_premul(BASE))
    );
}

#[test]
fn drawn_content_is_one_box_gaps_keep_it() {
    // The union is one bounding box (constant room and time): a quad in the gap between two
    // earlier draws is kept, though no pixel under it differs. Conservative, never wrong.
    let mut s = based();
    s.push_glyph(glyph_at(rect(0.0, 0.0, 5.0, 5.0)));
    s.push_glyph(glyph_at(rect(0.0, 100.0, 5.0, 5.0)));
    s.push_quad(base_quad(rect(0.0, 40.0, 100.0, 20.0)));
    assert_eq!(testing::instances(&s).quads.len(), 1);
}

#[test]
fn a_new_layer_keeps_what_was_drawn_below() {
    let mut s = based();
    s.push_glyph(glyph_at(rect(10.0, 10.0, 5.0, 5.0)));
    s.new_layer();
    s.push_quad(base_quad(SCREEN));
    assert_eq!(testing::instances(&s).quads.len(), 1);
}

#[test]
fn quad_differing_from_clear_colour_is_kept() {
    let translucent = Rgba(14, 14, 18, 200);
    let cases = [
        base_quad(rect(0.0, 0.0, 10.0, 10.0)).with_fill(Rgba(14, 14, 19, 255)),
        base_quad(rect(0.0, 0.0, 10.0, 10.0)).with_fill(translucent),
        Quad {
            border_width: 1.0,
            border: Rgba(255, 0, 0, 255),
            ..base_quad(rect(0.0, 0.0, 10.0, 10.0))
        },
        // A negative border width with a visible colour takes from the fill's coverage.
        Quad {
            border_width: -1.0,
            border: Rgba(255, 0, 0, 255),
            ..base_quad(rect(0.0, 0.0, 10.0, 10.0))
        },
        // An infinite width, even of a transparent border: the shader's coverage there is
        // undefined (WGSL may assume no infinities).
        Quad {
            border_width: f32::INFINITY,
            ..base_quad(rect(0.0, 0.0, 10.0, 10.0))
        },
    ];
    for (i, q) in cases.into_iter().enumerate() {
        let mut s = based();
        s.push_quad(q);
        assert_eq!(testing::instances(&s).quads.len(), 1, "case {i}");
    }
    // A NaN radius or border width is dropped before the colour is looked at, with or
    // without a clear colour (the scene's NaN rule), so the rule never sees it.
    for q in [
        Quad {
            border_width: f32::NAN,
            ..base_quad(rect(0.0, 0.0, 10.0, 10.0))
        },
        Quad {
            radii: [f32::NAN; 4],
            ..base_quad(rect(0.0, 0.0, 10.0, 10.0))
        },
    ] {
        let mut s = Scene::default();
        s.push_quad(q);
        assert_eq!(testing::instances(&s).quads.len(), 0);
    }
    // The same translucent colour as a translucent clear colour is kept too.
    let mut s = Scene::default();
    s.set_clear_color(translucent);
    s.push_quad(base_quad(SCREEN).with_fill(translucent));
    assert_eq!(testing::instances(&s).quads.len(), 1);
}

#[test]
fn a_finite_transparent_border_changes_nothing() {
    let mut s = based();
    s.push_quad(Quad {
        border_width: 3.0,
        border: Rgba(255, 0, 0, 0),
        ..base_quad(SCREEN)
    });
    assert_eq!(testing::instances(&s).quads.len(), 0);
}

#[test]
fn an_infinite_radius_keeps_a_clear_coloured_quad() {
    // With -inf the corner distance is NaN, and the reference writes a transparent pixel at
    // the corner: the quad changes pixels, so it is not dropped (found by the fuzzer, seed
    // 2463). +inf is limited to half a side there, but WGSL leaves infinities undefined, as it
    // does for an infinite border width, so both are kept.
    for radius in [f32::INFINITY, f32::NEG_INFINITY] {
        let mut s = based();
        s.push_quad(Quad {
            radii: [0.0, radius, 8.0, 0.0],
            ..base_quad(SCREEN)
        });
        assert_eq!(testing::instances(&s).quads.len(), 1, "radius {radius}");
    }
}

#[test]
fn without_a_clear_colour_nothing_is_dropped() {
    let mut s = Scene::default();
    s.push_quad(base_quad(SCREEN));
    assert_eq!(testing::instances(&s).quads.len(), 1);
}

#[test]
fn clear_forgets_the_colour_and_drawn_content() {
    let mut s = based();
    s.push_glyph(glyph_at(rect(10.0, 10.0, 5.0, 5.0)));
    s.clear();
    // No colour set since the clear: kept.
    s.push_quad(base_quad(SCREEN));
    assert_eq!(testing::instances(&s).quads.len(), 1);
    // Set again: the glyph of before the clear no longer counts.
    s.clear();
    s.set_clear_color(BASE);
    s.push_quad(base_quad(SCREEN));
    assert_eq!(testing::instances(&s).quads.len(), 0);
}

trait WithFill {
    fn with_fill(self, fill: Rgba) -> Self;
}

impl WithFill for Quad {
    fn with_fill(self, fill: Rgba) -> Quad {
        Quad { fill, ..self }
    }
}

/// A grey atlas of one solid texel. The scenes' glyphs sample the source rectangle (0, 0, 1, 1),
/// so each draws as a solid box in its colour.
fn solid_atlas() -> ReferenceAtlases {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::Resize(1),
        TextureUpload::region(Atlas::Grey, 0, 0, 1, 1, vec![255]),
    ]);
    atlases
}

/// What the renderer shows for `scene` on the screen cleared to `BASE`, by the reference
/// renderer.
fn shown(scene: &Scene) -> Image {
    render(scene, BASE, SURFACE, &solid_atlas()).image
}

/// The screen with nothing drawn on it: every pixel `BASE`, which is opaque.
fn cleared() -> Image {
    Image::filled(SURFACE, [BASE.0, BASE.1, BASE.2, BASE.3])
}

/// A navigator mid-slide, as the gallery paints one: the shell and the navigator in the clear
/// colour, the lower page's content (a card and text) shifted left under a translucent
/// shield, then the upper page sliding in from the right with its own background in the clear
/// colour and its card, all in a navigator clip.
fn slide(s: &mut Scene) {
    let card = Rgba(40, 40, 50, 255);
    s.push_quad(base_quad(SCREEN));
    s.push_clip(rect(0.0, 20.0, 100.0, 160.0));
    s.push_quad(base_quad(rect(0.0, 20.0, 100.0, 160.0)));
    s.push_quad(quad_at(rect(-20.0, 30.0, 60.0, 30.0)).with_fill(card));
    // Light text: the helpers' colour (alpha 4) rounds away in 8 bits on this background.
    s.push_glyph(Glyph {
        color: Rgba(230, 230, 230, 255),
        ..glyph_at(rect(-10.0, 70.0, 30.0, 8.0))
    });
    s.push_quad(base_quad(rect(-30.0, 20.0, 100.0, 160.0)).with_fill(Rgba(0, 0, 0, 60)));
    s.push_quad(base_quad(rect(55.5, 20.0, 100.0, 160.0)));
    s.push_quad(quad_at(rect(60.5, 30.0, 30.0, 30.0)).with_fill(card));
    s.pop_clip();
}

#[test]
fn rule_drops_change_no_pixel_of_the_reference() {
    let mut with = based();
    slide(&mut with);
    let mut without = Scene::default();
    slide(&mut without);
    // The shell and navigator backgrounds go; the upper page's, over the lower page, stays.
    assert_eq!(testing::instances(&without).quads.len(), 6);
    assert_eq!(testing::instances(&with).quads.len(), 4);
    let diff = compare_rgba(&shown(&with).pixels, &shown(&without).pixels, SURFACE.w);
    assert_eq!(diff.differing_pixels, 0, "{diff:?}");
    // The comparison sees the scene: it changes pixels of the cleared screen, and the text
    // shows through the shield (at y = 74 it is drawn, at y = 90 only the shield is).
    let image = shown(&with);
    assert!(compare_rgba(&image.pixels, &cleared().pixels, SURFACE.w).differing_pixels > 0);
    assert_ne!(image.pixel(5, 74), image.pixel(5, 90));
}

#[test]
fn a_root_background_with_nothing_else_is_the_cleared_surface() {
    // As `App::frame` sends it: the root's background is the clear colour, so the scene is
    // empty and every pixel of the surface is the clear colour.
    let mut s = based();
    s.push_quad(base_quad(SCREEN));
    assert_eq!(s.instance_counts(), [0; 7]);
    let diff = compare_rgba(&shown(&s).pixels, &cleared().pixels, SURFACE.w);
    assert_eq!(diff.differing_pixels, 0, "{diff:?}");
}

#[test]
fn content_outside_the_clip_does_not_keep_it() {
    // The quad's unclipped extent covers the glyph, but the clip keeps it away from it.
    let mut s = based();
    s.push_glyph(glyph_at(rect(80.0, 80.0, 10.0, 10.0)));
    s.push_clip(rect(0.0, 0.0, 50.0, 50.0));
    s.push_quad(base_quad(SCREEN));
    s.pop_clip();
    assert_eq!(testing::instances(&s).quads.len(), 0);
}

#[test]
fn negative_size_quad_over_content_is_kept() {
    // A negative width is rasterised leftwards: this one covers 20..60 across, over the glyph.
    // (The quad shader writes about zero alpha there once the negative extent is 1 px or more;
    // the rule keeps the quad, as it decides by the area covered.)
    let mut s = based();
    s.push_glyph(glyph_at(rect(30.0, 10.0, 5.0, 5.0)));
    s.push_quad(base_quad(rect(60.0, 0.0, -40.0, 50.0)));
    assert_eq!(testing::instances(&s).quads.len(), 1);
}

#[test]
fn nan_bounds_are_culled_infinite_sizes_kept() {
    // A NaN edge (or an infinite origin with an infinite size, whose far edge is NaN) draws
    // nothing and is culled, colour or not.
    for r in [
        rect(f32::NAN, 0.0, 10.0, 10.0),
        rect(0.0, 0.0, f32::NAN, 10.0),
        rect(f32::NEG_INFINITY, 0.0, f32::INFINITY, 10.0),
    ] {
        let mut s = based();
        s.push_quad(base_quad(r));
        let mut plain = Scene::default();
        plain.push_quad(base_quad(r));
        assert_eq!(
            (
                testing::instances(&s).quads.len(),
                testing::instances(&plain).quads.len()
            ),
            (0, 0),
            "{r:?}"
        );
    }
    // An infinite size is a quad like any other without a clear colour. The rule keeps it
    // even over nothing: its shader maths is NaN, so the reference writes transparent pixels
    // (found by the fuzzer, seed 2799), and it is kept over earlier content too.
    let huge = rect(0.0, 0.0, f32::INFINITY, 10.0);
    let mut plain = Scene::default();
    plain.push_quad(base_quad(huge));
    assert_eq!(testing::instances(&plain).quads.len(), 1, "no clear colour");
    let mut s = based();
    s.push_quad(base_quad(huge));
    assert_eq!(testing::instances(&s).quads.len(), 1, "over nothing");
    let mut s = based();
    s.push_glyph(glyph_at(rect(50.0, 0.0, 5.0, 5.0)));
    s.push_quad(base_quad(huge));
    assert_eq!(testing::instances(&s).quads.len(), 1, "over a glyph");
}
