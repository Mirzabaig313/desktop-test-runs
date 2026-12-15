//! The raised surface's shadow: the menu's (E2) at the default look's Touch density, the one a
//! `Flex::shadow` box draws.

use framebind_core::Rgba;

use crate::{Levels, raised_shadow_style};

#[test]
fn the_raised_shadow_is_the_menus_e2() {
    let light = raised_shadow_style(false);
    let dark = raised_shadow_style(true);
    assert_eq!(
        (light.dy, light.blur, light.color),
        (6.0, 10.0, Rgba(9, 9, 11, 26))
    );
    assert_eq!(
        (dark.dy, dark.blur, dark.color),
        (6.0, 10.0, Rgba(0, 0, 0, 128))
    );
}

#[test]
fn the_raised_shadow_is_the_raised_levels_shadow() {
    for dark in [false, true] {
        assert_eq!(
            Some(raised_shadow_style(dark)),
            Levels::standard(dark).raised.shadow,
            "dark = {dark}"
        );
    }
}

#[test]
fn the_dark_shadow_is_deeper_than_the_light_one() {
    let (light, dark) = (raised_shadow_style(false), raised_shadow_style(true));
    assert!(dark.color.3 > light.color.3);
    assert_eq!((dark.dy, dark.blur), (light.dy, light.blur));
}
