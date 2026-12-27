//! The Soft look: its tokens against the design's tables (zinc neutrals, indigo accent), the
//! contrast of every text pair and control edge, its controls at both densities, and what an
//! app pays to install it. The numbers are the design's, written out here and not read back
//! from the look.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::testing;
use framebind_core::{
    BuildCx, Density, Dimension, EditBuffer, ElementId, LayoutStyle, Rgba, View, signal,
};
use framebind_test::{TestApp, heap};

use super::{MS, Slot, app_at, contrast, premul, probe};
use crate::hover::{half_way, over};
use crate::soft::menu_shadow;
use crate::theme::faded;
use crate::{
    Accent, ButtonShape, ButtonVariant, ColorRole, Colors, Controls, DEFAULT_LOOK, Levels, Look,
    LookInput, Material, MaterialRole, RADIUS, SOFT, SPACE, SegmentedStyle, TOUCH_CONTROLS, Theme,
    ToggleShape, TypeRole, button, card, column, default_theme, icon_button, icons, set_look, text,
    text_field, theme_source,
};

fn input(dark: bool, density: Density) -> LookInput {
    LookInput::new(dark, density)
}

fn soft(dark: bool, density: Density) -> crate::Theme {
    SOFT.theme(input(dark, density))
}

const WHITE: Rgba = Rgba(255, 255, 255, 255);

// ---- the design's tables ----

/// The design's colours as a `Colors`, light.
const LIGHT: Colors = Colors {
    background: Rgba(250, 250, 250, 255),       // Page: zinc 50
    surface: WHITE,                             // Surface
    surface_pressed: Rgba(244, 244, 245, 255),  // Fill: zinc 100
    on_surface: Rgba(24, 24, 27, 255),          // Text: zinc 900
    on_surface_muted: Rgba(113, 113, 122, 255), // Secondary text: zinc 500
    primary: Rgba(79, 70, 229, 255),            // Accent text: indigo 600
    on_primary: WHITE,                          // White label
    primary_pressed: Rgba(55, 48, 163, 255),    // Primary pressed: indigo 800
    outline: Rgba(212, 212, 216, 255),          // Button border: zinc 300
    danger: Rgba(220, 38, 38, 255),             // Danger text: red 600
    scrim: Rgba(9, 9, 11, 102),                 // Scrim: zinc 950 at 0.40
    separator: Rgba(228, 228, 231, 255),        // Line: zinc 200
    fill: Rgba(244, 244, 245, 255),             // Fill
    hover: Rgba(244, 244, 245, 255),            // Hover: Fill
    focus: Rgba(99, 102, 241, 255),             // Focus ring: indigo 500
    primary_fill: Rgba(79, 70, 229, 255),       // Button fill: indigo 600
    field_border: Rgba(113, 113, 122, 255),     // Field border: zinc 500
    danger_fill: Rgba(220, 38, 38, 255),        // Danger fill: red 600
    danger_hover: Rgba(185, 28, 28, 255),       // Danger hover: red 700
    danger_pressed: Rgba(153, 27, 27, 255),     // Danger pressed: red 800
    on_danger: WHITE,                           // White label
    segment_track: Rgba(244, 244, 245, 255),    // Sunken track: zinc 100
    segment_thumb: WHITE,                       // Thumb: white
    on_segment_track: Rgba(82, 82, 91, 255),    // Unchosen label on the fill: zinc 600
    control_accent: Rgba(79, 70, 229, 255),     // Accent on controls: indigo 600
    switch_on: Rgba(79, 70, 229, 255),          // On track: the accent on controls
    tile_blue: Rgba(244, 244, 245, 255),        // Tiles are `Fill`
    tile_orange: Rgba(244, 244, 245, 255),
    tile_purple: Rgba(244, 244, 245, 255),
    tile_indigo: Rgba(244, 244, 245, 255),
    tile_green: Rgba(244, 244, 245, 255),
    on_tile: Rgba(63, 63, 70, 255),              // Icons: zinc 700
    field_border_hover: Rgba(82, 82, 91, 255),   // Field border on hover: zinc 600
    accent_tint: Rgba(79, 70, 229, 20),          // Indigo 600 at 0.08
    accent_tint_strong: Rgba(79, 70, 229, 36),   // at 0.14
    on_surface_faint: Rgba(161, 161, 170, 255),  // Faint: zinc 400
    icon: Rgba(63, 63, 70, 255),                 // Icons: zinc 700
    chip_on: Rgba(24, 24, 27, 255),              // Chip on: zinc 900
    on_chip_on: Rgba(250, 250, 250, 255),        // zinc 50
    fill_pressed: Rgba(228, 228, 231, 255),      // Fill pressed: zinc 200
    switch_knob: WHITE,                          // The knob
    switch_off: Rgba(113, 113, 122, 255),        // Off track: zinc 500
    switch_off_hover: Rgba(82, 82, 91, 255),     // Off track on hover: zinc 600
    danger_container: Rgba(254, 226, 226, 255),  // Notice, danger: red 100
    on_danger_container: Rgba(127, 29, 29, 255), // Its text: red 900
    chrome: Rgba(244, 244, 245, 255),            // Window chrome: zinc 100
    on_chrome: Rgba(82, 82, 91, 255),            // Text on it: zinc 600
    on_chrome_muted: Rgba(82, 82, 91, 255),
    sidebar_selected: WHITE, // The selected sidebar row: Surface
    on_sidebar_selected: Rgba(24, 24, 27, 255), // Text: zinc 900
    sidebar_icon: Rgba(82, 82, 91, 255), // As the label
};

/// The design's colours as a `Colors`, dark.
const DARK: Colors = Colors {
    background: Rgba(9, 9, 11, 255),            // Page: zinc 950
    surface: Rgba(24, 24, 27, 255),             // Surface: zinc 900
    surface_pressed: Rgba(39, 39, 42, 255),     // Fill: zinc 800
    on_surface: Rgba(250, 250, 250, 255),       // Text: zinc 50
    on_surface_muted: Rgba(161, 161, 170, 255), // Secondary text: zinc 400
    primary: Rgba(129, 140, 248, 255),          // Accent text: indigo 400
    on_primary: WHITE,                          // White label
    primary_pressed: Rgba(67, 56, 202, 255),    // Primary pressed: indigo 700
    outline: Rgba(63, 63, 70, 255),             // Button border: zinc 700
    danger: Rgba(248, 113, 113, 255),           // Danger text: red 400
    scrim: Rgba(0, 0, 0, 153),                  // Scrim: black at 0.60
    separator: Rgba(39, 39, 42, 255),           // Line: zinc 800
    fill: Rgba(39, 39, 42, 255),                // Fill
    hover: Rgba(39, 39, 42, 255),               // Hover: Fill
    focus: Rgba(129, 140, 248, 255),            // Focus ring: indigo 400
    primary_fill: Rgba(79, 70, 229, 255),       // Button fill: indigo 600
    field_border: Rgba(113, 113, 122, 255),     // Field border: zinc 500
    danger_fill: Rgba(220, 38, 38, 255),        // Danger fill: red 600 (the same in dark)
    danger_hover: Rgba(185, 28, 28, 255),       // Danger hover: red 700
    danger_pressed: Rgba(153, 27, 27, 255),     // Danger pressed: red 800
    on_danger: WHITE,                           // White label
    segment_track: Rgba(9, 9, 11, 255),         // Sunken track: zinc 950
    segment_thumb: Rgba(39, 39, 42, 255),       // Thumb: zinc 800
    on_segment_track: Rgba(161, 161, 170, 255), // Unchosen label on the fill: zinc 400
    control_accent: Rgba(99, 102, 241, 255),    // Accent on controls: indigo 500
    switch_on: Rgba(99, 102, 241, 255),         // On track: the accent on controls
    tile_blue: Rgba(39, 39, 42, 255),           // Tiles are `Fill`
    tile_orange: Rgba(39, 39, 42, 255),
    tile_purple: Rgba(39, 39, 42, 255),
    tile_indigo: Rgba(39, 39, 42, 255),
    tile_green: Rgba(39, 39, 42, 255),
    on_tile: Rgba(212, 212, 216, 255),            // Icons: zinc 300
    field_border_hover: Rgba(161, 161, 170, 255), // Field border on hover: zinc 400
    accent_tint: Rgba(129, 140, 248, 31),         // Indigo 400 at 0.12
    accent_tint_strong: Rgba(129, 140, 248, 51),  // at 0.20
    on_surface_faint: Rgba(113, 113, 122, 255),   // Faint: zinc 500
    icon: Rgba(212, 212, 216, 255),               // Icons: zinc 300
    chip_on: Rgba(250, 250, 250, 255),            // Chip on: zinc 50
    on_chip_on: Rgba(9, 9, 11, 255),              // zinc 950
    fill_pressed: Rgba(63, 63, 70, 255),          // Fill pressed: zinc 700
    switch_knob: WHITE,                           // The knob
    switch_off: Rgba(113, 113, 122, 255),         // Off track: zinc 500
    switch_off_hover: Rgba(161, 161, 170, 255),   // Off track on hover: zinc 400
    danger_container: Rgba(69, 10, 10, 255),      // Notice, danger: red 950
    on_danger_container: Rgba(254, 202, 202, 255), // Its text: red 200
    chrome: Rgba(9, 9, 11, 255),                  // Window chrome: zinc 950
    on_chrome: Rgba(161, 161, 170, 255),          // Text on it: zinc 400
    on_chrome_muted: Rgba(161, 161, 170, 255),
    sidebar_selected: Rgba(39, 39, 42, 255), // The selected sidebar row: Fill
    on_sidebar_selected: Rgba(250, 250, 250, 255), // Text: zinc 50
    sidebar_icon: Rgba(161, 161, 170, 255),  // As the label
};

/// Size, line height in dp and weight of each role, `Touch` then `Compact`.
const TYPE_TOUCH: [(TypeRole, f32, f32, u16); 5] = [
    (TypeRole::Title, 20.0, 26.0, 600),
    (TypeRole::Headline, 16.0, 22.0, 600),
    (TypeRole::Body, 16.0, 24.0, 400),
    (TypeRole::Label, 15.0, 20.0, 500),
    (TypeRole::Caption, 13.0, 18.0, 400),
];
const TYPE_COMPACT: [(TypeRole, f32, f32, u16); 5] = [
    (TypeRole::Title, 15.0, 20.0, 600),
    (TypeRole::Headline, 13.0, 18.0, 600),
    (TypeRole::Body, 13.0, 20.0, 400),
    (TypeRole::Label, 13.0, 18.0, 500),
    (TypeRole::Caption, 12.0, 16.0, 400),
];

fn assert_colors(actual: Colors, expected: Colors, name: &str) {
    for role in [
        ColorRole::Background,
        ColorRole::Surface,
        ColorRole::SurfacePressed,
        ColorRole::OnSurface,
        ColorRole::OnSurfaceMuted,
        ColorRole::Primary,
        ColorRole::OnPrimary,
        ColorRole::PrimaryPressed,
        ColorRole::Outline,
        ColorRole::Danger,
        ColorRole::Scrim,
        ColorRole::Separator,
        ColorRole::Fill,
        ColorRole::Hover,
        ColorRole::Focus,
        ColorRole::PrimaryFill,
        ColorRole::FieldBorder,
        ColorRole::DangerFill,
        ColorRole::DangerHover,
        ColorRole::DangerPressed,
        ColorRole::OnDanger,
        ColorRole::SegmentTrack,
        ColorRole::SegmentThumb,
        ColorRole::OnSegmentTrack,
        ColorRole::DangerContainer,
        ColorRole::OnDangerContainer,
    ] {
        assert_eq!(actual.get(role), expected.get(role), "{name} {role:?}");
    }
}

fn assert_type(theme: &crate::Theme, table: &[(TypeRole, f32, f32, u16)], name: &str) {
    for &(role, size, line, weight) in table {
        let style = theme.type_scale.get(role);
        assert_eq!(style.size, size, "{name} {role:?} size");
        assert!(
            (style.size * style.line_height - line).abs() < 0.001,
            "{name} {role:?} line height {} x {} is not {line}",
            style.size,
            style.line_height
        );
        assert_eq!(style.weight, weight, "{name} {role:?} weight");
    }
}

#[test]
fn soft_matches_the_design_tables() {
    for density in [Density::Touch, Density::Compact] {
        // The tables give `Hover` the value of `Fill`, and so does `Touch`. At `Compact`,
        // where a pointer hovers, it is `SurfacePressed` at 0.6: see
        // `the_compact_hover_is_weaker_than_a_press`.
        let table = |table: Colors| match density {
            Density::Compact => {
                table.with_role(ColorRole::Hover, faded(table.surface_pressed, 0.6))
            }
            _ => table,
        };
        assert_colors(soft(false, density).colors, table(LIGHT), "light");
        assert_colors(soft(true, density).colors, table(DARK), "dark");
    }
    assert_type(&soft(false, Density::Touch), &TYPE_TOUCH, "touch");
    assert_type(&soft(true, Density::Touch), &TYPE_TOUCH, "touch dark");
    assert_type(&soft(false, Density::Compact), &TYPE_COMPACT, "compact");
    // The steps the five `Space` fields name are the 4 dp base's 4, 8, 12, 16 and 24.
    let t = soft(false, Density::Touch);
    assert_eq!(
        (t.space.xs, t.space.s, t.space.m, t.space.l, t.space.xl),
        (4.0, 8.0, 12.0, 16.0, 24.0)
    );
    // Menu items, button and field, card.
    assert_eq!((t.radius.s, t.radius.m, t.radius.l), (8.0, 12.0, 16.0));
    assert_eq!(t.radius.full, 999.0);
    let c = soft(false, Density::Compact);
    assert_eq!((c.radius.s, c.radius.m, c.radius.l), (6.0, 8.0, 12.0));
    // Every material is solid; a menu, a sheet and a dialog are one step lighter than the
    // card in the dark theme (zinc 800, `Fill`).
    for dark in [false, true] {
        let t = soft(dark, Density::Touch);
        for role in [
            MaterialRole::Bar,
            MaterialRole::Floating,
            MaterialRole::Sheet,
            MaterialRole::Card,
        ] {
            let colour = if dark && role == MaterialRole::Sheet {
                ColorRole::Fill
            } else {
                ColorRole::Surface
            };
            assert_eq!(t.materials.get(role), Material::Solid(colour), "{role:?}");
        }
    }
}

#[test]
fn the_compact_hover_is_weaker_than_a_press() {
    for dark in [false, true] {
        let touch = soft(dark, Density::Touch).colors;
        assert_eq!(touch.hover, touch.surface_pressed, "touch, dark {dark}");
        let c = soft(dark, Density::Compact).colors;
        let Rgba(r, g, b, _) = c.surface_pressed;
        assert_eq!(c.hover, Rgba(r, g, b, 153), "compact, dark {dark}");
        // What a plain button draws on each: on the sheet (a dialog, a menu), which is `Fill` in the
        // dark theme, half of `FillPressed`.
        let sheet = soft(dark, Density::Compact).materials.sheet.fill(&c);
        let on_sheet = half_way(None, c.fill_pressed);
        for (name, under, hover, pressed) in [
            ("surface", c.surface, c.hover, c.surface_pressed),
            ("page", c.background, c.hover, c.surface_pressed),
            ("sheet", sheet, on_sheet, c.fill_pressed),
        ] {
            let lit = over(hover, Some(under));
            assert_ne!(lit, under, "it shows on the {name}, dark {dark}");
            assert_ne!(lit, pressed, "and is no press on the {name}, dark {dark}");
            assert_ne!(pressed, under, "the press on the {name}, dark {dark}");
            let ratio = contrast(c.on_surface, lit);
            assert!(ratio >= 4.5, "text on it, dark {dark}: {ratio:.2}");
        }
    }
}

#[test]
fn soft_controls_match_touch_and_compact() {
    let touch = Controls::new(48.0, 44.0, 56.0, 1.0, 1.0, 2.0, 2.0)
        .with_focus_ring_gap(true)
        .with_button_shape(ButtonShape::Rounded(12.0))
        .with_toggle_shape(ToggleShape::Track)
        // A 42 dp track, a 3 dp thumb inset, 2 dp between segments, 14 dp beside a label.
        .with_segmented(
            SegmentedStyle::new(42.0, 3.0, 2.0, 14.0).with_track_line(1.0, ColorRole::Separator),
        );
    let compact = Controls::new(24.0, 32.0, 32.0, 1.0, 1.0, 2.0, 2.0)
        .with_focus_ring_gap(true)
        .with_button_shape(ButtonShape::Rounded(8.0))
        .with_toggle_shape(ToggleShape::Track)
        // A 30 dp track with a 24 dp thumb (inset 2 and a 1 dp line).
        .with_segmented(
            SegmentedStyle::new(30.0, 2.0, 2.0, 10.0).with_track_line(1.0, ColorRole::Separator),
        )
        // The styles of the switch, list, chip, top bar and search field (`control_tokens.rs` has the
        // numbers): `Compact` differs from `Touch` in all but the tab bar and the search field.
        .with_switch(crate::SwitchStyle::new(
            32.0,
            18.0,
            14.0,
            2.0,
            4.0,
            TOUCH_CONTROLS.switch.knob_shadow,
        ))
        .with_list(
            crate::ListStyle::new(32.0, 44.0, 10.0, 22.0, 22.0, 10.0, 16.0)
                .with_leading_gap(10.0)
                .with_tile(6.0, Some((1.0, ColorRole::Separator))),
        )
        .with_chip(crate::ChipStyle::new(24.0, 9.0, 6.0, 12.0).with_fill(ColorRole::Surface))
        .with_top_bar(crate::TopBarStyle::new(48.0, 48.0, 28.0, 28.0))
        // The checkbox, the radio and the slider (`control_tokens.rs` has the numbers).
        .with_checkbox(crate::CheckboxStyle::new(16.0, 4.0, 1.5, 2.0))
        .with_radio(crate::RadioStyle::new(16.0, 1.5, 6.0))
        .with_slider(crate::SliderStyle::new(4.0, 14.0, 16.0))
        // A scroll bar that stays (`control_tokens.rs` has no scroll bar: proposed).
        .with_scroll_bar(
            crate::ScrollBarStyle::new(8.0, 2.0, 24.0)
                .with_fades(false)
                .with_thumb_role(ColorRole::Outline),
        );
    for dark in [false, true] {
        // The secondary button is white in the light theme and `Fill` in the dark one.
        let tonal = if dark {
            ColorRole::Fill
        } else {
            ColorRole::Surface
        };
        assert_eq!(
            soft(dark, Density::Touch).controls,
            touch.with_tonal_fill(tonal),
            "dark {dark}"
        );
        assert_eq!(
            soft(dark, Density::Compact).controls,
            compact.with_tonal_fill(tonal),
            "dark {dark}"
        );
    }
}

// ---- contrast ----

/// The text pairs of the design's contrast table and the label of a pressed tonal
/// button, each with its smallest ratio. Secondary text on the 100 fill is not a pair of this
/// look's roles: the design sets it in a darker step there (600), because 500 on 100 is
/// 4.40:1. The pressed tonal label is `Primary` on `Outline`, which a transient state holds to
/// the 3:1 of large text, as the default look's test does.
fn text_pairs(c: &Colors) -> [(&'static str, Rgba, Rgba, f64); 17] {
    [
        ("text/surface", c.on_surface, c.surface, 4.5),
        ("text/page", c.on_surface, c.background, 4.5),
        ("text/fill", c.on_surface, c.fill, 4.5),
        ("text/hover", c.on_surface, c.hover, 4.5),
        ("muted/surface", c.on_surface_muted, c.surface, 4.5),
        ("muted/page", c.on_surface_muted, c.background, 4.5),
        ("accent text/surface", c.primary, c.surface, 4.5),
        ("accent text/page", c.primary, c.background, 4.5),
        ("accent text/fill", c.primary, c.fill, 4.5),
        ("white/primary fill", c.on_primary, c.primary_fill, 4.5),
        (
            "white/primary pressed",
            c.on_primary,
            c.primary_pressed,
            4.5,
        ),
        ("danger text/surface", c.danger, c.surface, 4.5),
        ("danger text/page", c.danger, c.background, 4.5),
        ("pressed tonal", c.primary, c.outline, 3.0),
        ("white/danger fill", c.on_danger, c.danger_fill, 4.5),
        ("white/danger hover", c.on_danger, c.danger_hover, 4.5),
        ("white/danger pressed", c.on_danger, c.danger_pressed, 4.5),
    ]
}

fn assert_pairs(colors: &Colors, name: &str) {
    for (pair, fg, bg, min) in text_pairs(colors) {
        let ratio = contrast(fg, bg);
        assert!(ratio >= min, "{name} {pair}: {ratio:.2} is under {min}");
    }
}

#[test]
fn text_pairs_meet_aa_contrast() {
    for (dark, name) in [(false, "light"), (true, "dark")] {
        assert_pairs(&soft(dark, Density::Touch).colors, name);
    }
}

/// A notice's danger tone: its text, and its button's label, on the danger container. Red 900 on
/// red 100 in light and red 200 on red 950 in dark, at both densities.
#[test]
fn danger_containers_meet_aa_contrast() {
    let expected = [
        (false, Rgba(254, 226, 226, 255), Rgba(127, 29, 29, 255)),
        (true, Rgba(69, 10, 10, 255), Rgba(254, 202, 202, 255)),
    ];
    for (dark, container, text) in expected {
        for density in [Density::Touch, Density::Compact] {
            let c = soft(dark, density).colors;
            assert_eq!(
                (c.danger_container, c.on_danger_container),
                (container, text),
                "dark {dark}"
            );
            let ratio = contrast(c.on_danger_container, c.danger_container);
            assert!(ratio >= 4.5, "dark {dark}: {ratio:.2} is under 4.5");
        }
    }
}

#[test]
fn control_edges_meet_three_to_one() {
    // The field border (also the checkbox and radio border and the off track) is a role,
    // and the focus ring reads at 3:1 on the card.
    for (dark, name) in [(false, "light"), (true, "dark")] {
        let c = soft(dark, Density::Touch).colors;
        let raised = if dark { Rgba(39, 39, 42, 255) } else { WHITE };
        for (surface, on) in [
            (c.surface, "surface"),
            (c.background, "page"),
            (c.fill, "fill"),
            (raised, "raised"),
        ] {
            let ratio = contrast(c.field_border, surface);
            assert!(ratio >= 3.0, "{name} field border/{on}: {ratio:.2}");
        }
        let ratio = contrast(c.focus, c.surface);
        assert!(ratio >= 3.0, "{name} focus ring/surface: {ratio:.2}");
        // The edges of the switch, the chip and the fields: the accent on controls (6.29:1 and 3.97:1 on the
        // surface), the on track and the hovered field border and off track.
        for (role, edge) in [
            (c.control_accent, "control accent"),
            (c.switch_on, "switch on"),
            (c.switch_off, "switch off"),
            (c.field_border_hover, "field border on hover"),
            (c.switch_off_hover, "switch off on hover"),
        ] {
            for (surface, on) in [(c.surface, "surface"), (c.background, "page")] {
                let ratio = contrast(role, surface);
                assert!(ratio >= 3.0, "{name} {edge}/{on}: {ratio:.2}");
            }
        }
        let want = if dark { 3.97 } else { 6.29 };
        let ratio = contrast(c.control_accent, c.surface);
        assert!(
            (ratio - want).abs() < 0.02,
            "{name} control accent/surface: {ratio:.2}"
        );
    }
}

#[test]
fn button_border_stays_a_named_hairline() {
    // The secondary button and the chip keep a hairline (the maintainer's choice), so their
    // border is the one control edge under 3:1: 1.48:1 in light and 1.70:1 in dark on `Surface`.
    // The text field's border is its own role, zinc 500, so the field passes WCAG 1.4.11's 3:1.
    for (dark, expected) in [(false, 1.48), (true, 1.70)] {
        let c = soft(dark, Density::Touch).colors;
        let ratio = contrast(c.outline, c.surface);
        assert!((ratio - expected).abs() < 0.02, "dark {dark}: {ratio:.3}");
        assert!(ratio < 3.0);
    }
}

// ---- the other inputs ----

#[test]
fn soft_is_the_default_look() {
    let accent = Accent::new(Rgba(0, 120, 60, 255), Rgba(120, 240, 180, 255));
    for dark in [false, true] {
        for density in [Density::Touch, Density::Compact] {
            for flags in [[false; 3], [true; 3]] {
                let i = LookInput::new(dark, density)
                    .with_reduce_transparency(flags[0])
                    .with_increase_contrast(flags[1])
                    .with_power_saving(flags[2]);
                assert_eq!(SOFT.theme(i), DEFAULT_LOOK.theme(i), "{i:?}");
                assert_eq!(
                    DEFAULT_LOOK.theme(i),
                    crate::soft::soft_theme(i),
                    "{i:?}: the default look is soft_theme"
                );
                assert_eq!(
                    SOFT.with_accent(accent).theme(i),
                    DEFAULT_LOOK.with_accent(accent).theme(i),
                    "{i:?} with an accent"
                );
            }
        }
    }
}

#[test]
fn the_public_tokens_are_soft_at_touch() {
    for dark in [false, true] {
        assert_eq!(
            default_theme(dark),
            soft(dark, Density::Touch),
            "dark {dark}"
        );
        assert_eq!(
            Levels::standard(dark),
            soft(dark, Density::Touch).levels,
            "dark {dark}"
        );
        assert_eq!(
            menu_shadow(dark),
            soft(dark, Density::Touch)
                .levels
                .raised
                .shadow
                .expect("E2 casts a shadow"),
            "dark {dark}"
        );
    }
    let touch = soft(false, Density::Touch);
    assert_eq!(TOUCH_CONTROLS, touch.controls);
    assert_eq!((RADIUS, SPACE), (touch.radius, touch.space));
    assert_eq!(
        Theme::new(touch.colors, touch.type_scale, SPACE, RADIUS),
        touch
    );
}

#[test]
fn an_app_with_no_look_draws_soft() {
    let mut app = app_at(400, 1.0, || column((card((text("Card"),)),)));
    app.repaint_all();
    let frame = app.frame(MS).expect("drawn");
    let i = testing::instances(&frame.scene);
    let c = soft(false, Density::Touch).colors;
    let hairline = i
        .quads
        .iter()
        .find(|q| q.fill == premul(c.surface) && q.border_width == 1.0)
        .expect("a card with a 1 dp line and the Soft surface fill");
    assert_eq!(hairline.border, premul(c.separator));
    assert!(i.shadows.is_empty(), "a resting card casts no shadow");
}

#[test]
fn soft_accent_reaches_the_accent_roles() {
    let accent = Accent::new(Rgba(0, 120, 60, 255), Rgba(120, 240, 180, 255));
    let look = SOFT.with_accent(accent);
    for (dark, color) in [(false, accent.light), (true, accent.dark)] {
        let themed = look.theme(input(dark, Density::Touch)).colors;
        let plain = soft(dark, Density::Touch).colors;
        for role in [ColorRole::Primary, ColorRole::PrimaryFill, ColorRole::Focus] {
            assert_eq!(themed.get(role), color, "{role:?}, dark {dark}");
        }
        // The label is the one that reads on the accent: black on the light dark-theme green.
        assert_eq!(themed.on_primary, crate::on_accent(color), "dark {dark}");
        for role in [ColorRole::Surface, ColorRole::Outline] {
            assert_eq!(themed.get(role), plain.get(role), "{role:?}, dark {dark}");
        }
    }
}

#[test]
fn increase_contrast_strengthens_separators_and_muted_text() {
    for dark in [false, true] {
        let rest = soft(dark, Density::Touch);
        let strong = SOFT.theme(LookInput::new(dark, Density::Touch).with_increase_contrast(true));
        assert_pairs(
            &strong.colors,
            if dark {
                "dark, strong"
            } else {
                "light, strong"
            },
        );
        let edge = Rgba(113, 113, 122, 255);
        // `Outline` is also the pressed tonal fill and the progress track, so it keeps its value.
        assert_eq!(
            strong.colors.outline, rest.colors.outline,
            "outline, dark {dark}"
        );
        assert_eq!(strong.colors.separator, edge, "separator, dark {dark}");
        let muted = if dark {
            Rgba(212, 212, 216, 255)
        } else {
            Rgba(82, 82, 91, 255)
        };
        assert_eq!(strong.colors.on_surface_muted, muted, "muted, dark {dark}");
        for (fg, bg) in [
            (strong.colors.on_surface_muted, strong.colors.fill),
            (strong.colors.on_surface_muted, strong.colors.surface),
        ] {
            assert!(contrast(fg, bg) >= contrast(rest.colors.on_surface_muted, bg));
        }
        assert!(
            contrast(strong.colors.on_surface_muted, strong.colors.fill) >= 4.5,
            "muted on the fill, dark {dark}"
        );
    }
}

#[test]
fn transparency_and_power_settings_leave_soft_alone() {
    for dark in [false, true] {
        let rest = soft(dark, Density::Touch);
        let themed = SOFT.theme(
            LookInput::new(dark, Density::Touch)
                .with_reduce_transparency(true)
                .with_power_saving(true),
        );
        assert_eq!(themed, rest, "dark {dark}");
    }
}

// ---- in an app ----

/// A button, a one-line row (the look's `row_height`) and a text, with their boxes.
fn controls_app() -> (TestApp, [Slot; 3]) {
    let slots: [Slot; 3] = std::array::from_fn(|_| Slot::default());
    let given = slots.clone();
    let app = TestApp::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            column((
                probe(button("Save"), &given[0]),
                probe(look_row, &given[1]),
                probe(text_field(signal(EditBuffer::new("name"))), &given[2]),
                icon_button(icons::PLUS, "Add"),
                text("Hello"),
            ))
            .build(cx)
        }
    });
    (app, slots)
}

fn look_row(cx: &mut BuildCx) -> ElementId {
    let source = theme_source(cx);
    let row = cx.element();
    cx.bind_layout(row, move || LayoutStyle {
        min_height: Dimension::Dp(source.get().controls.row_height),
        ..LayoutStyle::default()
    });
    row
}

fn heights(app: &TestApp, slots: &[Slot; 3]) -> [f32; 3] {
    slots.each_ref().map(|slot| {
        let id = slot.get().expect("built");
        app.app().layout_of(id).expect("alive").h
    })
}

#[test]
fn soft_controls_follow_the_density() {
    let (mut app, slots) = controls_app();
    app.update(|| set_look(SOFT));
    app.settle();
    // A button and a field are the 44 dp control height (tapped over the 48 dp target); a row
    // is the look's 56.
    assert_eq!(heights(&app, &slots), [44.0, 56.0, 44.0], "touch");
    app.app_mut().set_density(Density::Compact);
    app.settle();
    // A field is the 32 dp control height too: its padding centres its 20 dp line.
    assert_eq!(heights(&app, &slots), [32.0, 32.0, 32.0], "compact");
    app.app_mut().set_density(Density::Touch);
    app.settle();
    assert_eq!(heights(&app, &slots), [44.0, 56.0, 44.0], "touch again");
}

/// A look that differs from Soft in its type scale, radii and controls: Soft at `Compact`.
const COMPACT_SOFT: Look = Look::new(compact_soft);

fn compact_soft(input: LookInput) -> crate::Theme {
    crate::soft::soft_theme(LookInput {
        density: Density::Compact,
        ..input
    })
}

/// The heap operations of `set_look(SOFT)` on a warm page that shows `COMPACT_SOFT`: the new
/// values of the memos that follow the look signal. The look signal's write reuses its box and
/// the bindings it reruns touch no heap (106 before they kept their lists' room, 2026-12-17,
/// then 20 before a set reused its box, 2026-12-18; 94 before the controls' hit-outset bindings,
/// which read the theme).
const INSTALL_OPS: u64 = 18;
/// The heap operations of the first frame after it: Soft's type scale and controls differ from
/// the other look's, so text and boxes are laid out again (a colour-only switch draws that
/// frame with none). 195 on rustybuzz 0.20.1: 5 layouts, each 10 operations fewer on harfrust
/// with the Latin fixture font (2026-12-12). 145 before effect reruns kept their lists' room
/// (2026-12-17), then 111 before a set reused its box (2026-12-18).
const FIRST_FRAME_OPS: u64 = 103;

#[test]
fn installing_soft_allocates_as_pinned_then_steady() {
    let (mut app, _) = controls_app();
    // Warm: each look is installed once, so what a rerun reuses is set up.
    for look in [SOFT, COMPACT_SOFT, SOFT] {
        app.update(|| set_look(look));
        app.settle();
    }
    app.update(|| set_look(COMPACT_SOFT));
    app.settle();
    let ((), install) = heap::count(|| app.update(|| set_look(SOFT)));
    assert_eq!(install, INSTALL_OPS, "installing Soft");
    let (drawn, first) = heap::count(|| app.frame());
    assert!(drawn, "the install draws a frame");
    assert_eq!(
        first, FIRST_FRAME_OPS,
        "the first frame after installing Soft"
    );
    let (_, second) = heap::count(|| app.frame());
    assert_eq!(second, 0, "the next frame");
    app.assert_steady();
}

#[test]
fn at_rest_with_soft_wants_no_frame() {
    let (mut app, _) = controls_app();
    app.update(|| set_look(SOFT));
    app.settle();
    app.assert_at_rest();
}

#[test]
fn switching_back_to_soft_repaints_without_a_rebuild() {
    let builds = Rc::new(Cell::new(0));
    let counted = Rc::clone(&builds);
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            counted.set(counted.get() + 1);
            column((button("Go").variant(ButtonVariant::Tonal),)).build(cx)
        }
    });
    // A tonal button rests on white in the light theme, in the look an app starts with.
    let white = super::premul(Rgba(255, 255, 255, 255));
    assert!(
        scene_fills(&app).contains(&white),
        "the default look is Soft"
    );
    app.update(|| set_look(super::levels::PROBE));
    app.settle();
    assert!(!scene_fills(&app).contains(&white), "another look's fill");
    app.update(|| set_look(SOFT));
    app.settle();
    assert!(scene_fills(&app).contains(&white), "Soft's tonal fill");
    assert_eq!(builds.get(), 1, "no rebuild");
}

fn scene_fills(app: &TestApp) -> Vec<[f32; 4]> {
    let quads = framebind_core::testing::instances(app.scene()).quads;
    quads.iter().map(|q| q.fill).collect()
}
