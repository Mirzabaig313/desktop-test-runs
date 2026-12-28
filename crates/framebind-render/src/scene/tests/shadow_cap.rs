use super::*;
use crate::geometry::Size;
use crate::identity::compare_rgba;
use crate::testing::reference::{ReferenceAtlases, render};

/// A card's shadow at a scale of 3.25, in a light and a dark theme.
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

/// How far the shadow is drawn past `bounds`, in sigmas and without the margin.
fn reach_in_sigmas(s: Shadow) -> f32 {
    let bounds = s.bounds;
    let mut scene = Scene::default();
    scene.push_shadow(s);
    let clip = testing::instances(&scene).shadows[0].clip;
    let reach = bounds.x - clip[0];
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
    // Where the tail falls to 0.0098.
    let k = reach_in_sigmas(e3(E3_LIGHT));
    assert!((k - 2.335).abs() < 0.03, "{k} sigma");
}

#[test]
fn a_dark_e3_shadow_is_cut_at_2_74_sigma() {
    // Where the tail falls to 0.0033.
    let k = reach_in_sigmas(e3(E3_DARK));
    assert!((k - 2.721).abs() < 0.03, "{k} sigma");
}

#[test]
fn a_shadow_is_never_cut_past_three_sigma() {
    let opaque = reach_in_sigmas(e3(Rgba(0, 0, 0, 255)));
    assert!(opaque > 2.8 && opaque < 3.0, "{opaque} sigma");
    // The cap lies past 3 sigma, so nothing is cut.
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
    // Below the threshold everywhere, so only the margin is left.
    let k = reach_in_sigmas(e3(Rgba(0, 0, 0, 1)));
    assert!(k < 0.05, "{k} sigma");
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
    // 1,268 px wide and 1,033.5 px high.
    let uncapped = 1268.0 * (565.5 + 2.0 * 234.0);
    assert_eq!(uncapped, 1_310_478.0);
    let capped = 1268.0 * (565.5 + 2.0 * (2.335 * f64::from(SIGMA) + 1.0));
    assert!(
        (shaded - capped).abs() < 8_000.0,
        "{shaded} px² against {capped}"
    );
    assert!(shaded < 0.92 * uncapped, "{shaded} px² against {uncapped}");
}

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
