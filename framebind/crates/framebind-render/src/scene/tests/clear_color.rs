use super::*;
use crate::backend::{Atlas, TextureUpload};
use crate::geometry::Size;
use crate::identity::compare_rgba;
use crate::testing;
use crate::testing::reference::{Image, ReferenceAtlases, render};

const BASE: Rgba = Rgba(14, 14, 18, 255);
const SCREEN: Rect = rect(0.0, 0.0, 100.0, 200.0);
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
    s.push_quad(base_quad(rect(0.0, 10.0, 100.0, 50.0)));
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
        // The blur reaches 6 px, into the quad.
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
    // Touches the quad's top edge only.
    let mut s = based();
    s.push_quad(quad_at(rect(0.0, 0.0, 100.0, 20.0)));
    s.push_quad(base_quad(rect(0.0, 20.0, 100.0, 180.0)));
    assert_eq!(testing::instances(&s).quads.len(), 1);
    // Only the part inside the clip is drawn.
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
    // The scene keeps one box around everything painted, and the gap lies inside it.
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
        // A negative border takes from the fill's coverage.
        Quad {
            border_width: -1.0,
            border: Rgba(255, 0, 0, 255),
            ..base_quad(rect(0.0, 0.0, 10.0, 10.0))
        },
        // WGSL leaves infinities undefined.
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
    // With -inf the shader's distance is NaN and the reference writes transparent corners. With
    // +inf the result is undefined in WGSL.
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
    s.push_quad(base_quad(SCREEN));
    assert_eq!(testing::instances(&s).quads.len(), 1);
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

/// One solid texel, so a glyph draws as a box.
fn solid_atlas() -> ReferenceAtlases {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::Resize(1),
        TextureUpload::region(Atlas::Grey, 0, 0, 1, 1, vec![255]),
    ]);
    atlases
}

/// Drawn by the reference renderer over `BASE`.
fn shown(scene: &Scene) -> Image {
    render(scene, BASE, SURFACE, &solid_atlas()).image
}

fn cleared() -> Image {
    Image::filled(SURFACE, [BASE.0, BASE.1, BASE.2, BASE.3])
}

/// A navigation in progress: a lower page moves left under a translucent shield while an upper page
/// with its own background slides in from the right.
fn slide(s: &mut Scene) {
    let card = Rgba(40, 40, 50, 255);
    s.push_quad(base_quad(SCREEN));
    s.push_clip(rect(0.0, 20.0, 100.0, 160.0));
    s.push_quad(base_quad(rect(0.0, 20.0, 100.0, 160.0)));
    s.push_quad(quad_at(rect(-20.0, 30.0, 60.0, 30.0)).with_fill(card));
    // The helpers' colour is too faint to change a pixel here.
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
    // The upper page's background lies over the lower page, so it stays.
    assert_eq!(testing::instances(&without).quads.len(), 6);
    assert_eq!(testing::instances(&with).quads.len(), 4);
    let diff = compare_rgba(&shown(&with).pixels, &shown(&without).pixels, SURFACE.w);
    assert_eq!(diff.differing_pixels, 0, "{diff:?}");
    // The text shows at y = 74. At y = 90 there is only the shield.
    let image = shown(&with);
    assert!(compare_rgba(&image.pixels, &cleared().pixels, SURFACE.w).differing_pixels > 0);
    assert_ne!(image.pixel(5, 74), image.pixel(5, 90));
}

#[test]
fn a_root_background_with_nothing_else_is_the_cleared_surface() {
    let mut s = based();
    s.push_quad(base_quad(SCREEN));
    assert_eq!(s.instance_counts(), [0; 7]);
    let diff = compare_rgba(&shown(&s).pixels, &cleared().pixels, SURFACE.w);
    assert_eq!(diff.differing_pixels, 0, "{diff:?}");
}

#[test]
fn content_outside_the_clip_does_not_keep_it() {
    // Only the unclipped extent covers the glyph.
    let mut s = based();
    s.push_glyph(glyph_at(rect(80.0, 80.0, 10.0, 10.0)));
    s.push_clip(rect(0.0, 0.0, 50.0, 50.0));
    s.push_quad(base_quad(SCREEN));
    s.pop_clip();
    assert_eq!(testing::instances(&s).quads.len(), 0);
}

#[test]
fn negative_size_quad_over_content_is_kept() {
    // A negative width is rasterised leftwards: x 20 to 60, over the glyph.
    let mut s = based();
    s.push_glyph(glyph_at(rect(30.0, 10.0, 5.0, 5.0)));
    s.push_quad(base_quad(rect(60.0, 0.0, -40.0, 50.0)));
    assert_eq!(testing::instances(&s).quads.len(), 1);
}

#[test]
fn nan_bounds_are_culled_infinite_sizes_kept() {
    // The far edge of the last one is NaN.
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
    // The shader's result for it is NaN, not the clear colour.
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
