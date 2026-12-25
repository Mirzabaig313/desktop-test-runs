use super::*;
use framebind_render::geometry::Rect;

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
fn glass_style_draws_its_model() {
    // Every number of the model reaches the scene, its lengths in px at 2 px per dp; the tint
    // reaches no pixel.
    let rim = GlassRim::new([10.0, 20.0], [3.0, 4.0], 0.5, 3.0, 8.0, 0.1);
    let model = GlassModel::new(
        [0.1, 0.9, -0.3, 0.8],
        [0.4, 0.6],
        15.0,
        0.5,
        [(0.28, 33.5), (0.2, 16.5)],
        rim,
    );
    let style = GlassStyle::new(Rgba(1, 2, 3, 200), Rgba(4, 5, 6, 255)).with_model(model, model);
    let g = style.in_px(BOX, [4.0; 4], 2.0, 0.5);
    assert_eq!((g.tone, g.mix), (model.tone, model.mix));
    assert_eq!((g.blur_px, g.sharp_px), (30.0, 1.0));
    // B and L as fractions of the shorter side, 20 px, under their caps.
    assert!((g.lens.band_px - 5.6).abs() < 1e-5 && (g.lens.curve_px - 4.0).abs() < 1e-5);
    assert_eq!((g.rim.line, g.rim.glow), (rim.line, rim.glow));
    assert_eq!((g.rim.line_px, g.rim.glow_px), (1.0, 6.0));
    assert_eq!((g.rim.side_power, g.rim.floor), (8.0, 0.1));
    assert_eq!(g.fallback, Rgba(4, 5, 6, 255));
    assert_eq!(g.opacity, 0.5, "the surface fades as one");
    assert!(!g.fallback_only);
}

#[test]
fn lens_caps_hold_on_a_large_surface() {
    let model = GlassModel::IDENTITY.with_lens((0.28, 33.5), (0.2, 16.5));
    let style = GlassStyle::new(Rgba(0, 0, 0, 0), Rgba(0, 0, 0, 255)).with_model(model, model);
    let big = Rect {
        x: 0.0,
        y: 0.0,
        w: 800.0,
        h: 600.0,
    };
    let g = style.in_px(big, [0.0; 4], 2.0, 1.0);
    assert_eq!((g.lens.band_px, g.lens.curve_px), (67.0, 33.0));
}

#[test]
fn new_glass_style_changes_nothing() {
    // A style of `new` alone: the content under it as it is.
    let g = GlassStyle::new(Rgba(1, 2, 3, 0), Rgba(4, 5, 6, 255)).in_px(BOX, [0.0; 4], 3.0, 1.0);
    assert_eq!((g.blur_px, g.lens.band_px, g.border_width), (0.0, 0.0, 0.0));
    assert_eq!(
        (g.lens.curve_px, g.sharp_px, g.tone),
        (0.0, 0.0, [0.0, 1.0, 0.0, 1.0])
    );
    assert_eq!(
        (g.mix, g.rim.line, g.rim.glow),
        ([0.0; 2], [0.0; 2], [0.0; 2])
    );
}
