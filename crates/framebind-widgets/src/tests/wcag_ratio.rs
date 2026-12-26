//! The WCAG 2 contrast ratio of two colours, of sRGB bytes and of linear light.

use framebind_core::Rgba;

use super::premul;
use crate::{contrast_ratio, contrast_ratio_linear};

const WHITE: Rgba = Rgba(255, 255, 255, 255);
const BLACK: Rgba = Rgba(0, 0, 0, 255);

/// How far a computed ratio may be from the known one: f32 rounding, well under the 0.06 between
/// white on #777777 (4.48:1) and on #767676 (4.54:1).
const TOLERANCE: f32 = 0.005;

fn assert_ratio(got: f32, want: f32, what: &str) {
    assert!(
        (got - want).abs() < TOLERANCE,
        "{what}: {got} is not {want}:1"
    );
}

#[test]
fn known_ratios() {
    assert_ratio(contrast_ratio(BLACK, WHITE), 21.0, "black on white");
    let grey = Rgba(0x77, 0x77, 0x77, 255);
    assert_ratio(contrast_ratio(grey, WHITE), 4.478, "#777777 on white");
    assert_ratio(
        contrast_ratio(Rgba(0x76, 0x76, 0x76, 255), WHITE),
        4.542,
        "#767676 on white",
    );
    for color in [WHITE, BLACK, grey, Rgba(0x8F, 0x4C, 0x36, 255)] {
        assert_ratio(contrast_ratio(color, color), 1.0, "a colour on itself");
    }
}

#[test]
fn the_order_does_not_matter() {
    let pairs = [
        (BLACK, WHITE),
        (Rgba(0x77, 0x77, 0x77, 255), WHITE),
        (Rgba(0x8F, 0x4C, 0x36, 255), Rgba(0xFF, 0xB5, 0x9E, 255)),
    ];
    for (a, b) in pairs {
        assert_eq!(contrast_ratio(a, b), contrast_ratio(b, a), "{a:?} {b:?}");
        let (la, lb) = (premul(a), premul(b));
        assert_eq!(
            contrast_ratio_linear(la, lb),
            contrast_ratio_linear(lb, la),
            "{a:?} {b:?}"
        );
    }
}

#[test]
fn linear_light_matches_the_srgb_ratio() {
    let colors = [
        WHITE,
        BLACK,
        Rgba(0x77, 0x77, 0x77, 255),
        Rgba(0x8F, 0x4C, 0x36, 255),
        Rgba(0xFF, 0xB5, 0x9E, 255),
        Rgba(0x43, 0x38, 0xCA, 255),
        Rgba(0x10, 0xB9, 0x81, 255),
    ];
    for a in colors {
        for b in colors {
            assert_ratio(
                contrast_ratio_linear(premul(a), premul(b)),
                contrast_ratio(a, b),
                &format!("{a:?} on {b:?}"),
            );
        }
    }
    assert_ratio(
        contrast_ratio_linear([0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]),
        21.0,
        "black on white in linear light",
    );
}
