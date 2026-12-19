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
