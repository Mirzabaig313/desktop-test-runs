//! The fitted model's tables ([`glass_model`]): the anchors as the fit gave them, in dp, and the
//! slider's mix between them.

use framebind_core::{GlassMaterial, GlassModel};
use framebind_look_glass::glass_model;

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

const MATERIALS: [GlassMaterial; 3] = [
    GlassMaterial::Regular,
    GlassMaterial::Clear,
    GlassMaterial::Blur,
];

#[test]
fn params_interpolate_between_anchors() {
    // Slider 0.375 is the mean of the anchors 0.25 and 0.5, every number, both sizes.
    for dark in [false, true] {
        for material in MATERIALS {
            let [a, b, got] = [0.25, 0.5, 0.375].map(|s| glass_model(dark, material, s));
            for size in 0..2 {
                let (a, b, got) = (numbers(a[size]), numbers(b[size]), numbers(got[size]));
                for at in 0..got.len() {
                    let mean = (a[at] + b[at]) / 2.0;
                    let what = format!("{material:?} dark {dark} size {size} number {at}");
                    assert!(
                        (got[at] - mean).abs() < 1e-5,
                        "{what}: {} for {mean}",
                        got[at]
                    );
                }
            }
        }
    }
}

#[test]
fn anchors_are_the_fitted_rows_in_dp() {
    // Dark Regular at 0.5, large: 68 px over a sharp read of 10.6 px at 2x, so 34 and 5.3 dp.
    let [small, large] = glass_model(true, GlassMaterial::Regular, 0.5);
    assert_eq!((large.blur_dp, large.sharp_dp), (34.0, 5.3));
    assert_eq!(large.tone, [0.117, 0.941, -0.581, 0.919]);
    assert_eq!(large.mix, [0.46, 0.27]);
    assert_eq!((small.blur_dp, small.sharp_dp), (16.0, 0.5));
    assert_eq!(large.lens, [(0.34, 40.0), (0.22, 18.5)], "Regular's lens");
    assert_eq!(large.blur_bend, 0.0, "a wide blur is read straight");
    assert_eq!(
        (large.rim.line_dp, large.rim.glow_dp, large.rim.floor),
        (0.5, 3.0, 0.1)
    );
    // Light Regular keeps light on its straight sides, as Apple's captures do: floor 0.1.
    let [light, light_large] = glass_model(false, GlassMaterial::Regular, 0.5);
    assert_eq!(
        (light.rim.line_dp, light.rim.glow_dp, light.rim.floor),
        (1.0, 6.0, 0.1)
    );
    assert_eq!(light_large.blur_dp, 19.0);
    // The probe's slider 0 is its clearest end: Clear blurs least there.
    let clear = glass_model(true, GlassMaterial::Clear, 0.0)[0];
    assert_eq!((clear.blur_dp, clear.sharp_dp), (2.6, 0.5));
    assert_eq!((clear.mix, clear.blur_bend), ([1.0; 2], 1.0));
    assert_eq!(clear.lens, [(0.46, 43.5), (0.32, 17.5)], "Clear's lens");
}

#[test]
fn blur_is_regular_without_lens_or_light() {
    for dark in [false, true] {
        for slider in [0.0, 0.3, 1.0] {
            let regular = glass_model(dark, GlassMaterial::Regular, slider);
            let blur = glass_model(dark, GlassMaterial::Blur, slider);
            for (r, b) in regular.into_iter().zip(blur) {
                assert_eq!((b.tone, b.mix, b.blur_dp), (r.tone, r.mix, r.blur_dp));
                assert_eq!(b.lens, [(0.0, 0.0); 2]);
                assert_eq!((b.rim.line, b.rim.glow), ([0.0; 2], [0.0; 2]));
            }
        }
    }
}

#[test]
fn slider_outside_its_range_is_the_nearer_end() {
    let m = |s| glass_model(true, GlassMaterial::Regular, s);
    assert_eq!(m(-1.0), m(0.0));
    assert_eq!(m(f32::NAN), m(0.0));
    assert_eq!(m(2.0), m(1.0));
    assert_eq!(m(f32::INFINITY), m(1.0));
}
