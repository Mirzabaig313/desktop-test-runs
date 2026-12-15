//! The look tokens an app outside the crate builds with constructors: controls, materials, the
//! five new colour roles and a type style's weight.

use framebind_core::{FOCUS_RING_OFFSET_DP, FOCUS_RING_WIDTH_DP, Rgba};

use crate::{
    ButtonShape, ColorRole, Controls, GlassTokens, MIN_TOUCH_DP, Material, MaterialRole, Materials,
    TOUCH_CONTROLS, Theme, ToggleShape, TypeRole, TypeStyle, theme,
};

const RED: Rgba = Rgba(255, 0, 0, 255);

#[test]
fn touch_controls_are_softs_values() {
    let k = TOUCH_CONTROLS;
    assert_eq!(k.min_target, MIN_TOUCH_DP);
    assert_eq!(MIN_TOUCH_DP, 48.0);
    assert_eq!((k.control_height, k.row_height), (44.0, 56.0));
    assert_eq!((k.border_width, k.separator_width), (1.0, 1.0));
    assert_eq!(k.focus_ring_width, FOCUS_RING_WIDTH_DP);
    assert_eq!(k.focus_ring_offset, FOCUS_RING_OFFSET_DP);
    assert!(k.focus_ring_gap);
    assert_eq!(k.button_shape, ButtonShape::Rounded(12.0));
    assert_eq!(k.toggle_shape, ToggleShape::Track);
    assert_eq!(k.tonal_fill, ColorRole::Surface);
}

#[test]
fn controls_copies_change_one_field() {
    let k = Controls::new(24.0, 22.0, 28.0, 0.5, 0.5, 3.0, 0.0);
    assert_eq!(
        (k.min_target, k.control_height, k.row_height),
        (24.0, 22.0, 28.0)
    );
    assert_eq!((k.border_width, k.separator_width), (0.5, 0.5));
    assert_eq!((k.focus_ring_width, k.focus_ring_offset), (3.0, 0.0));
    assert!(!k.focus_ring_gap);
    assert_eq!(k.button_shape, ButtonShape::Capsule);
    assert_eq!(k.toggle_shape, ToggleShape::Track);

    let gap = k.with_focus_ring_gap(true);
    assert!(gap.focus_ring_gap);
    assert_eq!(gap.with_focus_ring_gap(false), k);
    let rounded = k.with_button_shape(ButtonShape::Rounded(6.0));
    assert_eq!(rounded.button_shape, ButtonShape::Rounded(6.0));
    assert_eq!(rounded.with_button_shape(ButtonShape::Capsule), k);
    let checkbox = k.with_toggle_shape(ToggleShape::Checkbox);
    assert_eq!(checkbox.toggle_shape, ToggleShape::Checkbox);
    assert_eq!(checkbox.with_toggle_shape(ToggleShape::Track), k);
}

#[test]
fn the_added_roles_hold_softs_values() {
    for dark in [false, true] {
        let c = theme(dark).colors;
        assert_ne!(
            c.separator, c.outline,
            "the line is lighter than the border, dark {dark}"
        );
        assert_eq!(c.fill, c.surface_pressed, "fill, dark {dark}");
        assert_eq!(c.hover, c.surface_pressed, "hover, dark {dark}");
        assert_eq!(
            c.primary_fill,
            Rgba(79, 70, 229, 255),
            "primary_fill, dark {dark}"
        );
        assert_eq!(
            c.field_border,
            Rgba(113, 113, 122, 255),
            "field_border, dark {dark}"
        );
    }
}

#[test]
fn the_new_roles_are_reached_by_role() {
    let light = theme(false).colors;
    for role in [
        ColorRole::Separator,
        ColorRole::Fill,
        ColorRole::Hover,
        ColorRole::Focus,
        ColorRole::PrimaryFill,
    ] {
        let one = light.with_role(role, RED);
        assert_eq!(one.get(role), RED, "{role:?}");
        assert_eq!(one.with_role(role, light.get(role)), light, "{role:?}");
    }
}

#[test]
fn a_type_style_has_a_weight() {
    for dark in [false, true] {
        let scale = theme(dark).type_scale;
        for (role, weight) in [
            (TypeRole::Title, 600),
            (TypeRole::Headline, 600),
            (TypeRole::Body, 400),
            (TypeRole::Label, 500),
            (TypeRole::Caption, 400),
        ] {
            assert_eq!(scale.get(role).weight, weight, "{role:?}");
            assert_eq!(scale.get(role).text_style().weight, weight, "{role:?}");
        }
    }
    let style = TypeStyle::new(20.0, 1.5);
    assert_eq!(style.weight, 400);
    let bold = style.with_weight(700);
    assert_eq!((bold.size, bold.line_height, bold.weight), (20.0, 1.5, 700));
    assert_eq!(bold.text_style().weight, 700);
}

#[test]
fn a_theme_copy_changes_one_part() {
    let t = theme(false);
    assert_eq!(t.controls, TOUCH_CONTROLS);
    assert_eq!(t.materials, Materials::default());
    let k = Controls::new(24.0, 24.0, 28.0, 0.5, 0.5, 3.0, 0.0);
    let controlled = t.with_controls(k);
    assert_eq!(controlled.controls, k);
    assert_eq!(controlled.with_controls(TOUCH_CONTROLS), t);
    let glass = Material::Solid(ColorRole::Background);
    let materials = Materials::new(glass, glass, glass, glass);
    let materialled = t.with_materials(materials);
    assert_eq!(materialled.materials, materials);
    assert_eq!(materialled.with_materials(Materials::default()), t);
    let built = Theme::new(t.colors, t.type_scale, t.space, t.radius);
    assert_eq!(built, t, "the four-part constructor keeps today's controls");
}

#[test]
fn materials_hold_one_material_per_role() {
    let solid = |role| Material::Solid(role);
    let m = Materials::new(
        solid(ColorRole::Background),
        solid(ColorRole::Surface),
        solid(ColorRole::Fill),
        solid(ColorRole::Scrim),
    );
    assert_eq!(m.get(MaterialRole::Bar), solid(ColorRole::Background));
    assert_eq!(m.get(MaterialRole::Floating), solid(ColorRole::Surface));
    assert_eq!(m.get(MaterialRole::Sheet), solid(ColorRole::Fill));
    assert_eq!(m.get(MaterialRole::Card), solid(ColorRole::Scrim));
    for role in [
        MaterialRole::Bar,
        MaterialRole::Floating,
        MaterialRole::Sheet,
        MaterialRole::Card,
    ] {
        assert_eq!(
            Materials::default().get(role),
            Material::Solid(ColorRole::Surface),
            "{role:?}"
        );
    }
}

#[test]
fn glass_tokens_constructor_sets_every_field() {
    let g = GlassTokens::new(
        Rgba(1, 1, 1, 1),
        Rgba(2, 2, 2, 2),
        20.0,
        8.0,
        Rgba(3, 3, 3, 3),
        (0.5, Rgba(4, 4, 4, 4)),
        Rgba(5, 5, 5, 5),
    );
    assert_eq!((g.tint, g.tint_clear), (Rgba(1, 1, 1, 1), Rgba(2, 2, 2, 2)));
    assert_eq!((g.blur_dp, g.lens_dp), (20.0, 8.0));
    assert_eq!(g.highlight, Rgba(3, 3, 3, 3));
    assert_eq!(g.border, (0.5, Rgba(4, 4, 4, 4)));
    assert_eq!(g.fallback, Rgba(5, 5, 5, 5));
}
