//! [`GlassStyle::mix`] and [`GlassModel::mix`]: every number of a glass between two styles, and
//! the size class between a style's two models.

use crate::{GlassModel, GlassRim, GlassStyle, Rgba};

/// Two models that share no number.
fn models() -> (GlassModel, GlassModel) {
    let a = GlassModel::new(
        [0.1, 0.9, -0.3, 1.0],
        [0.2, 0.4],
        2.0,
        0.5,
        [(0.2, 10.0), (0.1, 6.0)],
        GlassRim::new([10.0, 20.0], [2.0, 4.0], 0.5, 3.0, 4.0, 0.0),
    );
    let b = GlassModel::new(
        [0.3, 0.5, 0.1, 0.6],
        [0.6, 0.0],
        12.0,
        2.5,
        [(0.4, 30.0), (0.3, 16.0)],
        GlassRim::new([30.0, 40.0], [6.0, 0.0], 1.5, 9.0, 8.0, 0.2),
    )
    .with_blur_bend(0.8);
    (a, b)
}

/// Every number of `m`, in one order.
fn numbers(m: GlassModel) -> Vec<f32> {
    let r = m.rim;
    [
        &m.tone[..],
        &m.mix,
        &[m.blur_dp, m.sharp_dp, m.blur_bend],
        &[m.lens[0].0, m.lens[0].1, m.lens[1].0, m.lens[1].1],
        &r.line,
        &r.glow,
        &[r.line_dp, r.glow_dp, r.side_power, r.floor],
    ]
    .concat()
}

/// Two styles that share no number.
fn ends() -> (GlassStyle, GlassStyle) {
    let (m, n) = models();
    let a = GlassStyle::new(Rgba(0, 10, 20, 40), Rgba(200, 200, 200, 255))
        .with_border(0.0, Rgba(0, 0, 0, 0))
        .with_model(m, n)
        .with_shadow(4.0, 8.0, 0.1)
        .with_outline(0.5, 0.25, 0.2);
    let b = GlassStyle::new(Rgba(100, 110, 220, 240), Rgba(100, 100, 100, 255))
        .with_border(1.0, Rgba(0, 0, 0, 100))
        .with_model(n, m)
        .with_shadow(8.0, 16.0, 0.3)
        .with_outline(1.0, -0.25, 0.6);
    (a, b)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

/// Whether every number of `got` is the mean of the two at the same place.
fn means(got: GlassModel, a: GlassModel, b: GlassModel) -> Result<(), String> {
    let (got, a, b) = (numbers(got), numbers(a), numbers(b));
    for at in 0..got.len() {
        let wanted = (a[at] + b[at]) / 2.0;
        if !close(got[at], wanted) {
            return Err(format!("number {at}: {} for {wanted}", got[at]));
        }
    }
    Ok(())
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
    assert!(close(m.border.0, 0.5));
    means(m.small, a.small, b.small).unwrap();
    means(m.large, a.large, b.large).unwrap();
    let shadow = m.shadow.expect("both have one");
    let wide = [
        (shadow.dy_dp, 6.0),
        (shadow.sigma_dp, 12.0),
        (shadow.alpha, 0.2),
    ];
    for (at, (got, wanted)) in wide.into_iter().enumerate() {
        assert!(close(got, wanted), "shadow number {at}: {got} for {wanted}");
    }
}

#[test]
fn outline_mixes_and_fades_by_its_alpha() {
    let (a, b) = ends();
    let m = a.mix(b, 0.5).outline.expect("both have one");
    assert_eq!((m.sides_dp, m.ends_dp), (0.75, 0.0));
    assert!(close(m.alpha, 0.4), "{m:?}");
    let bare = GlassStyle { outline: None, ..b };
    let half = a.mix(bare, 0.5).outline.expect("one end has one");
    assert_eq!(
        (half.sides_dp, half.ends_dp),
        (0.5, 0.25),
        "its shape stays"
    );
    assert!(close(half.alpha, 0.1), "{half:?}");
    assert_eq!(bare.mix(bare, 0.5).outline, None);
}

#[test]
fn shadow_of_one_end_fades_by_its_alpha() {
    let (a, b) = ends();
    let bare = GlassStyle { shadow: None, ..b };
    let half = a.mix(bare, 0.5).shadow.expect("one end has one");
    assert_eq!((half.dy_dp, half.sigma_dp), (4.0, 8.0), "its shape stays");
    assert!(close(half.alpha, 0.05), "{half:?}");
    assert_eq!(bare.mix(bare, 0.5).shadow, None);
}

#[test]
fn mix_with_an_infinite_number_is_never_nan() {
    let (a, b) = ends();
    let wide = a.with_model(a.small.with_blur_dp(f32::INFINITY), a.large);
    let m = wide.mix(b, 0.5);
    assert!(!m.small.blur_dp.is_nan());
    assert_eq!(wide.mix(b, 0.0), wide, "the start as it is");
}

#[test]
fn params_interpolate_between_anchors() {
    // The mix of two models at 0.5 is their mean, and a surface of 101 dp, half way from 62 to 140,
    // draws the mean of the small and the large model.
    let (a, b) = models();
    means(a.mix(b, 0.5), a, b).unwrap();
    let style = GlassStyle::new(Rgba(0, 0, 0, 0), Rgba(0, 0, 0, 255)).with_model(a, b);
    means(style.model_at(101.0), a, b).unwrap();
    assert_eq!(style.model_at(62.0), a);
    assert_eq!(style.model_at(30.0), a);
    assert_eq!(style.model_at(140.0), b);
    assert_eq!(style.model_at(400.0), b);
    assert_eq!(style.model_at(f32::NAN), a, "a NaN size is the small one");
}
