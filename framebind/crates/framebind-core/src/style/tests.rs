use super::*;
use framebind_render::geometry::Rect;
use framebind_render::scene::{GlassBand, GlassStop};

#[test]
fn sanitizers_keep_values_finite() {
    assert_eq!(length(f32::NAN), 0.0);
    assert_eq!(length(-3.0), 0.0);
    assert_eq!(length(f32::INFINITY), 0.0);
    assert_eq!(length(1e30), MAX_DP);
    assert_eq!(offset(-4.0), -4.0);
    assert_eq!(offset(f32::NEG_INFINITY), 0.0);
    assert_eq!(opacity(f32::NAN), 1.0);
    assert_eq!(opacity(2.0), 1.0);
    assert_eq!(opacity(-1.0), 0.0);
    assert_eq!(fade(Rgba(1, 2, 3, 200), 0.5), Rgba(1, 2, 3, 100));
    assert_eq!(fade(Rgba(1, 2, 3, 200), 1.0), Rgba(1, 2, 3, 200));
}

#[test]
fn scale_is_about_the_centre_with_no_translation() {
    let t = Transform::scale(0.9);
    assert_eq!((t.scale, t.pivot, t.dx, t.dy), (0.9, (0.5, 0.5), 0.0, 0.0));
}

#[test]
fn scale_about_keeps_its_pivot() {
    let t = Transform::scale_about(2.0, (0.0, 1.0));
    assert_eq!((t.scale, t.pivot, t.dx, t.dy), (2.0, (0.0, 1.0), 0.0, 0.0));
}

#[test]
fn then_translate_keeps_the_scale_and_pivot() {
    let t = Transform::scale_about(0.9, (0.0, 0.25)).then_translate(3.0, -4.0);
    assert_eq!(
        (t.scale, t.pivot, t.dx, t.dy),
        (0.9, (0.0, 0.25), 3.0, -4.0)
    );
}

#[test]
fn then_translate_adds_to_an_earlier_translation() {
    let t = Transform::translate(1.0, 2.0).then_translate(3.0, -4.0);
    assert_eq!((t.dx, t.dy), (4.0, -2.0));
}

#[test]
fn identity_and_translate_have_scale_one() {
    assert_eq!(Transform::IDENTITY.scale, 1.0);
    assert_eq!(Transform::IDENTITY.pivot, (0.5, 0.5));
    let t = Transform::translate(3.0, -4.0);
    assert_eq!((t.scale, t.pivot), (1.0, (0.5, 0.5)));
    assert_eq!(Transform::default(), Transform::IDENTITY);
}

#[test]
fn constructors_work_in_a_const() {
    const ENTER: Transform = Transform::scale(0.9).then_translate(1.0, 2.0);
    const AT_CORNER: Transform = Transform::scale_about(2.0, (0.0, 0.0));
    const SLIDE: Transform = Transform::translate(3.0, 4.0);
    assert_eq!((ENTER.scale, ENTER.dx, ENTER.dy), (0.9, 1.0, 2.0));
    assert_eq!((AT_CORNER.scale, AT_CORNER.pivot), (2.0, (0.0, 0.0)));
    assert_eq!((SLIDE.dx, SLIDE.dy), (3.0, 4.0));
}

#[test]
fn the_default_visual_darkens_nothing() {
    assert_eq!(Visual::default().darken, 0.0);
}

#[test]
fn the_darken_builder_sets_the_field() {
    let v = Visual::default().darken(0.3);
    assert_eq!(v.darken, 0.3);
    assert_eq!(
        v,
        Visual {
            darken: 0.3,
            ..Visual::default()
        }
    );
}

#[test]
fn the_darken_helper_maps_bad_values() {
    // Unlike opacity, the "not set" value is 0, so a number that is not one darkens nothing.
    for (given, want) in [
        (f32::NAN, 0.0),
        (f32::NEG_INFINITY, 0.0),
        (-1.0, 0.0),
        (0.0, 0.0),
        (0.3, 0.3),
        (1.0, 1.0),
        (2.0, 1.0),
        (f32::INFINITY, 1.0),
    ] {
        assert_eq!(darken(given), want, "{given}");
    }
}

#[test]
fn two_darkens_compose_as_two_black_layers() {
    assert_eq!(
        compose_darken(0.0, 0.3),
        0.3,
        "no layer above changes nothing"
    );
    assert_eq!(compose_darken(0.3, 0.0), 0.3);
    assert_eq!(compose_darken(0.5, 0.5), 0.75);
    assert_eq!(compose_darken(1.0, 0.3), 1.0, "black stays black");
    assert_eq!(compose_darken(0.3, 1.0), 1.0);
}

const BOX: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 40.0,
    h: 20.0,
};

#[test]
fn glass_lights_are_held_to_one() {
    let stop = |position, alpha| GlassStop { position, alpha };
    let stops = [
        stop(0.0, 0.9),
        stop(0.25, 0.3),
        stop(f32::NAN, f32::NAN),
        stop(0.75, 7.0),
        stop(1.0, -1.0),
    ];
    let style = GlassStyle::new(Rgba(1, 2, 3, 200), Rgba(4, 5, 6, 255))
        .with_highlight(1.0, stops)
        .with_specular(1.5, 0.8)
        .with_glow(14.0, f32::INFINITY);
    let g = style.in_px(BOX, [4.0; 4], 2.0, 0.5);
    assert_eq!(
        g.highlight,
        [
            stop(0.0, 0.9),
            stop(0.25, 0.3),
            stop(0.0, 0.0),
            stop(0.75, 1.0),
            stop(1.0, 0.0),
        ]
    );
    assert_eq!(g.highlight_width_px, 2.0);
    let band = |width_px, alpha| GlassBand { width_px, alpha };
    assert_eq!(g.specular, band(3.0, 0.8));
    assert_eq!(g.glow, band(28.0, 1.0));
    assert_eq!(
        (g.tint, g.fallback),
        (Rgba(1, 2, 3, 200), Rgba(4, 5, 6, 255))
    );
    assert_eq!(g.opacity, 0.5, "the surface fades as one");
    assert!(!g.fallback_only);
}

#[test]
fn new_glass_style_changes_nothing() {
    // A style of `new` alone: the content under it as it is, under the tint.
    let g = GlassStyle::new(Rgba(1, 2, 3, 0), Rgba(4, 5, 6, 255)).in_px(BOX, [0.0; 4], 3.0, 1.0);
    assert_eq!((g.blur_px, g.lens_px, g.border_width), (0.0, 0.0, 0.0));
    assert_eq!(
        (g.saturation, g.lift.contrast, g.lift.brightness),
        (1.0, 1.0, 1.0)
    );
    assert!(g.highlight.iter().all(|s| s.alpha == 0.0));
    assert_eq!((g.specular.alpha, g.glow.alpha), (0.0, 0.0));
}
