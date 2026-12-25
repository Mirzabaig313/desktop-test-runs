use super::*;

#[test]
fn blend_functions_hit_their_edge_cases() {
    assert_eq!(color_dodge(0.0, 1.0), 0.0);
    assert_eq!(color_dodge(0.5, 1.0), 1.0);
    assert!((color_dodge(0.2, 0.5) - 0.4).abs() < 1e-6);
    assert_eq!(color_burn(1.0, 0.0), 1.0);
    assert_eq!(color_burn(0.5, 0.0), 0.0);
    assert!((color_burn(0.8, 0.5) - 0.6).abs() < 1e-6);
    assert!((soft_light(0.25, 1.0) - 0.5).abs() < 1e-6);
    assert!((soft_light(0.64, 1.0) - 0.8).abs() < 1e-6);
    assert!((soft_light(0.5, 0.25) - 0.375).abs() < 1e-6);
    // Grey has no saturation; setting it on grey gives black.
    assert_eq!(set_sat([0.4, 0.4, 0.4], 0.7), [0.0; 3]);
    // Lifting luminosity past white is pulled back into range, keeping the luminosity.
    let c = set_lum([1.0, 0.0, 0.0], 0.9);
    assert!(c.iter().all(|v| (0.0..=1.0 + 1e-6).contains(v)), "{c:?}");
    assert!((lum(c) - 0.9).abs() < 1e-5);
    // A transparent backdrop leaves the source as it is in every blend mode.
    let src = [0.3, 0.2, 0.1, 0.5];
    for mode in [
        CompositeMode::Multiply,
        CompositeMode::HslHue,
        CompositeMode::ColorBurn,
    ] {
        let out = composite(mode, src, [0.0; 4]);
        assert!(
            out.iter().zip(src).all(|(a, b)| (a - b).abs() < 1e-6),
            "{mode:?}"
        );
    }
}

/// Each mode, by its number in the format, and one the format does not define.
fn modes() -> impl Iterator<Item = CompositeMode> {
    (0..=28).map(CompositeMode::new)
}

#[test]
fn a_mode_that_keeps_the_backdrop_keeps_every_bit() {
    // Premultiplied channels, with a rounding error over the alpha and over 1.
    let alphas = [0.0, 1.0 / 255.0, 0.3, 128.0 / 255.0, 0.999_999_9, 1.0];
    let shares = [0.0, 0.1, 1.0 / 3.0, 0.77, 1.0, 1.000_000_1];
    for mode in modes() {
        assert_eq!(composite(mode, CLEAR, CLEAR), CLEAR, "{mode:?}");
        let backdrops = alphas.iter().flat_map(|a| {
            let channels = shares.map(|s| s * a);
            channels.map(|r| channels.map(|g| channels.map(|b| [r, g, b, *a])))
        });
        let changed = backdrops
            .flatten()
            .flatten()
            .filter(|d| composite(mode, CLEAR, *d).map(f32::to_bits) != d.map(f32::to_bits));
        assert!(!keeps_backdrop(mode) || changed.count() == 0, "{mode:?}");
    }
}
