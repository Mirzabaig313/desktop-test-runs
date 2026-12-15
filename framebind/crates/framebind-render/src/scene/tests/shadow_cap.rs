//! A shadow draws no farther than its tail can change an 8-bit pixel: the reach is capped where
//! the colour's alpha times the Gaussian's tail is under 1/512.

use super::*;
use crate::geometry::Size;
use crate::identity::compare_rgba;
use crate::testing::reference::{ReferenceAtlases, render};

/// The overlay level's shadow (E3) at the Poco's scale of 3.25: sigma 24 dp, the card's box
/// moved down 20 dp, in the light theme's colour (zinc 950 at 0.20) and the dark theme's (black
/// at 0.60).
const SIGMA: f32 = 78.0;
const E3_LIGHT: Rgba = Rgba(9, 9, 11, 51);
const E3_DARK: Rgba = Rgba(0, 0, 0, 153);
const SURFACE: Size = Size { w: 1268, h: 2756 };

fn e3(color: Rgba) -> Shadow {
    Shadow {
        bounds: rect(52.0, 1199.25, 1164.0, 565.5),
        radius: 65.0,
        blur: SIGMA,
        color,
    }
}

/// How far past `bounds` the one shadow of `s` is clipped, in sigmas less the pixel of margin.
fn reach_in_sigmas(s: Shadow) -> f32 {
    let bounds = s.bounds;
    let mut scene = Scene::default();
    scene.push_shadow(s);
    let clip = testing::instances(&scene).shadows[0].clip;
    let reach = bounds.x - clip[0];
    // Every side reaches the same distance.
    assert!((bounds.y - clip[1] - reach).abs() < 0.01, "top");
    assert!(
        (clip[0] + clip[2] - bounds.x - bounds.w - reach).abs() < 0.01,
        "right"
    );
    assert!(
        (clip[1] + clip[3] - bounds.y - bounds.h - reach).abs() < 0.01,
        "bottom"
    );
    (reach - 1.0) / SIGMA
}

#[test]
fn a_light_e3_shadow_is_cut_at_2_34_sigma() {
    // alpha 0.2 times the tail under 1/512: the tail is 0.0098, 2.335 sigma by the true
    // Gaussian and 2.336 by the shader's erf.
    let k = reach_in_sigmas(e3(E3_LIGHT));
    assert!((k - 2.335).abs() < 0.03, "{k} sigma");
}

#[test]
fn a_dark_e3_shadow_is_cut_at_2_74_sigma() {
    // alpha 0.6: the tail is 0.0033, 2.721 sigma by the true Gaussian and 2.743 by the
    // shader's erf, which the cap follows.
    let k = reach_in_sigmas(e3(E3_DARK));
    assert!((k - 2.721).abs() < 0.03, "{k} sigma");
}

#[test]
fn a_shadow_is_never_cut_past_three_sigma() {
    // An opaque shadow of sigma 78 is cut near 2.9 sigma, under 3.
    let opaque = reach_in_sigmas(e3(Rgba(0, 0, 0, 255)));
    assert!(opaque > 2.8 && opaque < 3.0, "{opaque} sigma");
    // A sigma of 1 px: 2.9 sigma and the pixel of margin pass 3 sigma, so nothing is cut and
    // the clip stays the one pushed.
    let mut scene = Scene::default();
    scene.push_shadow(Shadow {
        blur: 1.0,
        ..e3(Rgba(0, 0, 0, 255))
    });
    assert_eq!(
        testing::instances(&scene).shadows[0].clip,
        NO_CLIP.to_array()
    );
}

#[test]
fn a_faint_shadow_reaches_a_pixel_past_its_bounds() {
    // alpha 1/255: under 1/512 even at the edge, so only the margin is drawn.
    let k = reach_in_sigmas(e3(Rgba(0, 0, 0, 1)));
    assert!(k < 0.05, "{k} sigma");
    // No alpha draws nothing visible either.
    let k = reach_in_sigmas(e3(Rgba(0, 0, 0, 0)));
    assert!(k < 0.05, "{k} sigma");
}

#[test]
fn the_cap_keeps_the_clip_a_clip_already_gave() {
    let mut scene = Scene::default();
    let inner = rect(300.0, 1300.0, 100.0, 100.0);
    scene.push_clip(inner);
    scene.push_shadow(e3(E3_LIGHT));
    assert_eq!(testing::instances(&scene).shadows[0].clip, inner.to_array());
}

#[test]
fn the_cap_lowers_the_shaded_shadow_area() {
    let mut scene = Scene::default();
    scene.push_shadow(e3(E3_LIGHT));
    let shaded = scene.cost(SURFACE).shadow.area_px;
    // The 3 sigma extent (234 px) on the surface: 1,268 wide, 1,033.5 high.
    let uncapped = 1268.0 * (565.5 + 2.0 * 234.0);
    assert_eq!(uncapped, 1_310_478.0);
    // The cap's extent: sigma 78 times 2.335, plus the margin, each side.
    let capped = 1268.0 * (565.5 + 2.0 * (2.335 * f64::from(SIGMA) + 1.0));
    assert!(
        (shaded - capped).abs() < 8_000.0,
        "{shaded} px² against {capped}"
    );
    assert!(shaded < 0.92 * uncapped, "{shaded} px² against {uncapped}");
}

/// The reference's pixels of `scene` over `clear`.
fn pixels(scene: &Scene, clear: Rgba, size: Size) -> Vec<u8> {
    render(scene, clear, size, &ReferenceAtlases::new())
        .image
        .pixels
}

#[test]
fn the_cap_leaves_the_image_unchanged() {
    let size = Size { w: 900, h: 700 };
    let backdrops = [
        Rgba(255, 255, 255, 255),
        Rgba(153, 153, 155, 255),
        Rgba(30, 30, 33, 255),
        Rgba(4, 4, 4, 255),
    ];
    for color in [E3_LIGHT, E3_DARK] {
        let shadow = || Shadow {
            bounds: rect(150.0, 170.0, 500.0, 260.0),
            radius: 40.0,
            blur: 40.0,
            color,
        };
        let mut capped = Scene::default();
        capped.push_shadow(shadow());
        assert_ne!(
            testing::instances(&capped).shadows[0].clip,
            NO_CLIP.to_array(),
            "the shadow is capped"
        );
        let mut full = Scene::default();
        full.push_shadow_reaching(shadow(), shadow_spread(40.0));
        for clear in backdrops {
            let drawn = pixels(&full, clear, size);
            assert_ne!(
                drawn,
                pixels(&Scene::default(), clear, size),
                "the shadow shows"
            );
            let diff = compare_rgba(&drawn, &pixels(&capped, clear, size), size.w);
            assert_eq!(
                diff.differing_pixels, 0,
                "{color:?} over {clear:?}: {diff:?}"
            );
        }
    }
}
