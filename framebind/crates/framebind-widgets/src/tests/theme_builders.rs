//! The theme tokens' constructors: an app outside the crate builds each `#[non_exhaustive]`
//! token struct with them, in a `const`.

use framebind_core::Rgba;

use crate::{
    ColorRole, Colors, RADIUS, Radius, SPACE, Space, Theme, TypeRole, TypeScale, TypeStyle,
    default_theme,
};

const STYLE: TypeStyle = TypeStyle::new(20.0, 1.5);
const SCALE: TypeScale = TypeScale::new(STYLE, STYLE, STYLE, STYLE, TypeStyle::new(10.0, 1.2));
const STEPS: Space = Space::new(2.0, 4.0, 6.0, 8.0, 10.0);
const RADII: Radius = Radius::new(1.0, 2.0, 3.0, 4.0);
const RED: Rgba = Rgba(255, 0, 0, 255);

#[test]
fn each_constructor_sets_every_field() {
    assert_eq!((STYLE.size, STYLE.line_height), (20.0, 1.5));
    assert_eq!(SCALE.get(TypeRole::Title), STYLE);
    assert_eq!(SCALE.get(TypeRole::Caption), TypeStyle::new(10.0, 1.2));
    assert_eq!(
        (STEPS.xs, STEPS.s, STEPS.m, STEPS.l, STEPS.xl),
        (2.0, 4.0, 6.0, 8.0, 10.0)
    );
    assert_eq!(
        (RADII.s, RADII.m, RADII.l, RADII.full),
        (1.0, 2.0, 3.0, 4.0)
    );
    assert_eq!(Space::new(4.0, 8.0, 12.0, 16.0, 24.0), SPACE);
    assert_eq!(Radius::new(8.0, 12.0, 16.0, 999.0), RADIUS);
}

#[test]
fn a_color_set_changes_one_role_and_keeps_the_others() {
    let light = default_theme(false).colors;
    let changed: Colors = light.with_role(ColorRole::Danger, RED);
    assert_eq!(changed.get(ColorRole::Danger), RED);
    assert_eq!(changed.with_role(ColorRole::Danger, light.danger), light);
    for role in [ColorRole::Background, ColorRole::Primary, ColorRole::Scrim] {
        let one = light.with_role(role, RED);
        assert_eq!(one.get(role), RED, "{role:?}");
        assert_eq!(one.with_role(role, light.get(role)), light, "{role:?}");
    }
}

#[test]
fn a_theme_is_built_from_its_parts() {
    let t = default_theme(true);
    let built = Theme::new(t.colors, t.type_scale, t.space, t.radius);
    // The constructor knows no theme, so its levels are the light ones.
    assert_eq!(built.levels, crate::Levels::standard(false));
    // The dark theme also has its own tonal fill and sheet material.
    let dark = built
        .with_levels(t.levels)
        .with_controls(t.controls)
        .with_materials(t.materials);
    assert_eq!(dark, t);
    let custom = Theme::new(t.colors, SCALE, STEPS, RADII);
    assert_eq!((custom.space, custom.radius), (STEPS, RADII));
}
