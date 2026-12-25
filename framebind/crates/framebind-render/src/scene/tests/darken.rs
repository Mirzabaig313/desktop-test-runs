//! [`Scene::set_darken`]: the colours of every primitive the scene stores are multiplied by
//! `1 - darken` when they become instances, in steps of 1/255, and a scene that is told nothing
//! darkens nothing.

use super::*;

/// A colour with four different channels and an alpha that is not opaque.
const PAINT: Rgba = Rgba(200, 120, 40, 180);
/// The factor of byte 77, which is `round(0.3 * 255)`, by the expression of the blend's
/// `1 - srcA`.
const FACTOR_77: f32 = 1.0 - 77.0 / 255.0;
/// The widths of the two lines of [`every_kind`]: one at least a pixel wide, one thinner.
const WIDE: f32 = 2.0;
const THIN: f32 = 0.5;

/// One primitive of each kind, apart from each other so they share a layer, and two lines (a
/// wide one, then a thin one, whose colour the instance scales by its width).
fn every_kind(s: &mut Scene) {
    s.push_quad(Quad {
        bounds: rect(0.0, 0.0, 8.0, 8.0),
        radii: [0.0; 4],
        fill: PAINT,
        border_width: 1.0,
        border: Rgba(10, 200, 90, 220),
    });
    s.push_shadow(Shadow {
        bounds: rect(20.0, 0.0, 8.0, 8.0),
        radius: 1.0,
        blur: 2.0,
        color: PAINT,
    });
    for (y, width) in [(20.0, WIDE), (30.0, THIN)] {
        s.push_line(Line {
            from: [0.0, y],
            to: [9.0, y],
            width,
            color: PAINT,
        });
    }
    s.push_glyph(Glyph {
        bounds: rect(40.0, 0.0, 8.0, 8.0),
        uv: R,
        color: PAINT,
    });
    s.push_color_glyph(color_glyph_at(rect(60.0, 0.0, 8.0, 8.0)));
    s.push_picture(picture_at(rect(80.0, 0.0, 8.0, 8.0)));
    s.push_glass(crate::test_support::glass_at(rect(60.0, 0.0, 8.0, 8.0)));
}

/// The scene `every_kind` makes under `darken`, set before the first push.
fn darkened(darken: f32) -> Scene {
    let mut s = Scene::default();
    s.set_darken(darken);
    every_kind(&mut s);
    s
}

/// The instance bytes of every kind, one list per kind.
fn instance_bytes(s: &Scene) -> Vec<Vec<u8>> {
    let d = testing::instances(s);
    vec![
        bytemuck::cast_slice::<_, u8>(&d.shadows).to_vec(),
        bytemuck::cast_slice::<_, u8>(&d.glass).to_vec(),
        bytemuck::cast_slice::<_, u8>(&d.quads).to_vec(),
        bytemuck::cast_slice::<_, u8>(&d.pictures).to_vec(),
        bytemuck::cast_slice::<_, u8>(&d.lines).to_vec(),
        bytemuck::cast_slice::<_, u8>(&d.glyphs).to_vec(),
        bytemuck::cast_slice::<_, u8>(&d.color_glyphs).to_vec(),
    ]
}

/// `colour` premultiplied and linear, its red, green and blue times `k`.
fn expected(colour: Rgba, k: f32) -> [f32; 4] {
    let [r, g, b, a] = to_linear_premul(colour);
    [r * k, g * k, b * k, a]
}

/// A line's colour as the instance writes it: darkened, then scaled by the thin width.
fn expected_line(k: f32, scale: f32) -> [f32; 4] {
    expected(PAINT, k).map(|v| v * scale)
}

#[test]
fn a_default_scene_darkens_nothing() {
    assert_eq!(Scene::default().darken, 0);
    let mut s = Scene::default();
    every_kind(&mut s);
    let d = testing::instances(&s);
    assert_eq!(d.quads[0].fill, expected(PAINT, 1.0));
    assert_eq!(d.quads[0].border, expected(Rgba(10, 200, 90, 220), 1.0));
    assert_eq!(d.shadows[0].color, expected(PAINT, 1.0));
    assert_eq!(d.lines[0].color, expected_line(1.0, 1.0));
    assert_eq!(d.lines[1].color, expected_line(1.0, THIN));
    assert_eq!(d.glyphs[0].color, expected(PAINT, 1.0));
    assert_eq!(d.color_glyphs[0].color_factor, 1.0);
}

#[test]
fn darken_zero_gives_the_instances_of_no_call() {
    let mut never = Scene::default();
    every_kind(&mut never);
    // A darken that was set and set back to 0 is the same as one never set.
    let mut set_back = Scene::default();
    set_back.set_darken(0.6);
    set_back.set_darken(0.0);
    every_kind(&mut set_back);
    assert_eq!(instance_bytes(&set_back), instance_bytes(&never));
}

#[test]
fn darken_scales_the_colour_of_every_kind() {
    let d = testing::instances(&darkened(0.3));
    let k = FACTOR_77;
    assert_eq!(d.quads[0].fill, expected(PAINT, k));
    assert_eq!(d.quads[0].border, expected(Rgba(10, 200, 90, 220), k));
    assert_eq!(d.shadows[0].color, expected(PAINT, k));
    assert_eq!(d.lines[0].color, expected_line(k, 1.0));
    assert_eq!(d.lines[1].color, expected_line(k, THIN));
    assert_eq!(d.glyphs[0].color, expected(PAINT, k));
    // The alpha is the colour's own, not darkened.
    assert_eq!(d.quads[0].fill[3], to_linear_premul(PAINT)[3]);
    assert_eq!(d.shadows[0].color[3], to_linear_premul(PAINT)[3]);
}

#[test]
fn a_colour_glyph_carries_the_factor() {
    let d = testing::instances(&darkened(0.3));
    assert_eq!(d.color_glyphs[0].color_factor, FACTOR_77);
    assert_eq!(d.color_glyphs[0].opacity, 1.0, "the alpha is not darkened");
}

#[test]
fn set_darken_takes_steps_of_one_255th() {
    // 0.3 is 76.5000030 steps, which rounds to 77; so do the values around it up to 77.49.
    let at = |darken| instance_bytes(&darkened(darken));
    assert_eq!(at(0.3), at(77.0 / 255.0));
    assert_eq!(at(0.3), at(77.4 / 255.0));
    assert_ne!(at(0.3), at(76.4 / 255.0), "76 steps are another darken");
    assert_ne!(at(0.3), at(77.6 / 255.0), "78 steps are another darken");
    assert_eq!(darkened(0.3).quads[0].darken, 77);
}

/// The first red, green and blue of `kind`'s first instance summed (a glass surface's tint),
/// or for a colour glyph and a picture its factor: what a darken lowers.
fn weight(s: &Scene, kind: Kind) -> f32 {
    let d = testing::instances(s);
    let rgb = |c: [f32; 4]| c[0] + c[1] + c[2];
    match kind {
        Kind::Shadow => rgb(d.shadows[0].color),
        Kind::Glass => rgb(d.glass[0].tint),
        Kind::Quad => rgb(d.quads[0].fill),
        Kind::Picture => d.pictures[0].color_factor,
        Kind::Line => rgb(d.lines[0].color),
        Kind::Glyph => rgb(d.glyphs[0].color),
        Kind::ColorGlyph => d.color_glyphs[0].color_factor,
    }
}

#[test]
fn every_kind_takes_the_darken() {
    // The match in `weight` is exhaustive: a new kind fails to compile until it is added there,
    // and then this test fails until the kind's conversion applies the darken.
    let kinds = [
        Kind::Shadow,
        Kind::Glass,
        Kind::Quad,
        Kind::Picture,
        Kind::Line,
        Kind::Glyph,
        Kind::ColorGlyph,
    ];
    assert_eq!(kinds.len(), INSTANCE_KINDS);
    let (plain, dark) = (darkened(0.0), darkened(0.5));
    for kind in kinds {
        assert!(
            weight(&dark, kind) < weight(&plain, kind),
            "{kind:?} is not darkened"
        );
    }
}

#[test]
fn each_primitive_keeps_its_own_darken() {
    // The darken is stored with each primitive: one pushed before the call keeps its own.
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(0.0, 0.0, 4.0, 4.0)));
    s.set_darken(0.3);
    s.push_quad(quad_at(rect(10.0, 0.0, 4.0, 4.0)));
    let d = testing::instances(&s);
    assert_eq!(d.quads[0].fill, expected(C, 1.0));
    assert_eq!(d.quads[1].fill, expected(C, FACTOR_77));
}

#[test]
fn negative_and_not_a_number_values_darken_nothing() {
    let plain = instance_bytes(&darkened(0.0));
    for bad in [f32::NAN, f32::NEG_INFINITY, -1.0] {
        let s = darkened(bad);
        assert_eq!(s.quads[0].darken, 0, "{bad}");
        assert_eq!(instance_bytes(&s), plain, "{bad}");
    }
}

#[test]
fn values_above_one_darken_to_black() {
    for bad in [f32::INFINITY, 2.0] {
        let s = darkened(bad);
        assert_eq!(s.quads[0].darken, 255, "{bad}");
        let d = testing::instances(&s);
        assert_eq!(&d.quads[0].fill[..3], [0.0; 3], "{bad}");
        assert_eq!(d.quads[0].fill[3], to_linear_premul(PAINT)[3], "{bad}");
        assert_eq!(d.color_glyphs[0].color_factor, 0.0, "{bad}");
    }
}

#[test]
fn clear_resets_the_darken() {
    let mut s = Scene::default();
    s.set_darken(0.5);
    s.clear();
    assert_eq!(s.darken, 0);
    every_kind(&mut s);
    let mut fresh = Scene::default();
    every_kind(&mut fresh);
    assert_eq!(instance_bytes(&s), instance_bytes(&fresh));
}

/// The clear colour of the tests below, and a quad filled with it over a small surface.
const BASE: Rgba = Rgba(14, 14, 18, 255);

fn base_quad() -> Quad {
    Quad {
        fill: BASE,
        ..quad_at(rect(0.0, 0.0, 100.0, 100.0))
    }
}

#[test]
fn a_darkened_clear_coloured_quad_is_kept() {
    let mut s = Scene::default();
    s.set_clear_color(BASE);
    s.set_darken(0.3);
    s.push_quad(base_quad());
    assert_eq!(s.instance_counts(), [0, 0, 1, 0, 0, 0, 0]);
    let fill = testing::instances(&s).quads[0].fill;
    assert_eq!(fill, expected(BASE, FACTOR_77), "kept, and darkened");
}

#[test]
fn clear_coloured_quad_is_dropped_at_darken_zero() {
    let mut s = Scene::default();
    s.set_clear_color(BASE);
    s.set_darken(0.3);
    s.set_darken(0.0);
    s.push_quad(base_quad());
    assert!(s.is_empty());
}

#[test]
fn a_kept_darkened_quad_keeps_later_clear_quads() {
    // Kept, the quad counts as painted: a later clear-coloured quad over it is kept too.
    let mut s = Scene::default();
    s.set_clear_color(BASE);
    s.set_darken(0.3);
    s.push_quad(base_quad());
    s.set_darken(0.0);
    s.push_quad(base_quad());
    assert_eq!(s.instance_counts(), [0, 0, 2, 0, 0, 0, 0]);
}
