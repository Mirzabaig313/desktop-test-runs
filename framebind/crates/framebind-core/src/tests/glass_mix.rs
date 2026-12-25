//! [`GlassStyle::mix`]: every number of a glass between two styles.

use crate::{GlassStop, GlassStyle, Rgba};

fn stops(alpha: f32, shift: f32) -> [GlassStop; 5] {
    [0.0, 0.2, 0.4, 0.6, 0.8].map(|position| GlassStop {
        position: position + shift,
        alpha,
    })
}

/// Two styles that share no number.
fn ends() -> (GlassStyle, GlassStyle) {
    let a = GlassStyle::new(Rgba(0, 10, 20, 40), Rgba(200, 200, 200, 255))
        .with_border(0.0, Rgba(0, 0, 0, 0))
        .with_blur_dp(2.0)
        .with_lens_dp(4.0)
        .with_saturation(1.0)
        .with_lift(0.8, 1.0)
        .with_highlight(1.0, stops(0.2, 0.0))
        .with_specular(1.0, 0.1)
        .with_glow(6.0, 0.3);
    let b = GlassStyle::new(Rgba(100, 110, 220, 240), Rgba(100, 100, 100, 255))
        .with_border(1.0, Rgba(0, 0, 0, 100))
        .with_blur_dp(12.0)
        .with_lens_dp(8.0)
        .with_saturation(2.0)
        .with_lift(1.0, 1.2)
        .with_highlight(2.0, stops(0.4, 0.2))
        .with_specular(2.0, 0.5)
        .with_glow(14.0, 0.1);
    (a, b)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn mix_gives_each_end_exactly() {
    let (a, b) = ends();
    assert_eq!(a.mix(b, 0.0), a);
    assert_eq!(a.mix(b, 1.0), b);
    for outside in [-2.0, f32::NEG_INFINITY, f32::NAN] {
        assert_eq!(a.mix(b, outside), a, "{outside}");
    }
    for outside in [1.5, f32::INFINITY] {
        assert_eq!(a.mix(b, outside), b, "{outside}");
    }
}

#[test]
fn mix_moves_every_number() {
    let (a, b) = ends();
    let m = a.mix(b, 0.5);
    assert_eq!(m.tint, Rgba(50, 60, 120, 140));
    assert_eq!(m.fallback, Rgba(150, 150, 150, 255));
    assert_eq!(m.border.1, Rgba(0, 0, 0, 50));
    let wide = [
        (m.border.0, 0.5),
        (m.blur_dp, 7.0),
        (m.lens_dp, 6.0),
        (m.saturation, 1.5),
        (m.lift.contrast, 0.9),
        (m.lift.brightness, 1.1),
        (m.highlight_dp, 1.5),
        (m.highlight[1].position, 0.3),
        (m.highlight[4].alpha, 0.3),
        (m.specular.0, 1.5),
        (m.specular.1, 0.3),
        (m.glow.0, 10.0),
        (m.glow.1, 0.2),
    ];
    for (at, (got, wanted)) in wide.into_iter().enumerate() {
        assert!(close(got, wanted), "number {at}: {got} for {wanted}");
    }
}

#[test]
fn mix_with_an_infinite_number_is_never_nan() {
    let (a, b) = ends();
    let m = a.with_blur_dp(f32::INFINITY).mix(b, 0.5);
    assert!(!m.blur_dp.is_nan());
    let same = a.with_blur_dp(f32::INFINITY);
    assert_eq!(same.mix(b, 0.0).lens_dp, same.lens_dp, "the start as it is");
}
