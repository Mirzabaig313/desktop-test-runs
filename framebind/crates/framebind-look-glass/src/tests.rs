//! The Glass look's tokens against the design's tables, the contrast of its text pairs, its
//! display-setting fallbacks, and the gallery's Home drawn with it.

use framebind_core::{
    Density, EditBuffer, GlassLevel, GlassMaterial, GlassModel, GlassStyle, Rgba, ShadowStyle,
    signal, testing,
};
use framebind_gallery::{Layout, gallery_with_looks};
use framebind_render::color::to_linear_premul;
use framebind_test::accesskit::Role;
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::{
    Accent, ButtonShape, ButtonVariant, CheckboxStyle, ChipStyle, ColorRole, Colors, Controls,
    GlassTokens, ListStyle, Look, LookInput, Material, MaterialRole, RadioStyle, SearchStyle,
    SegmentedStyle, SliderStyle, SwitchStyle, TabBarStyle, Theme, ToggleShape, TopBarStyle,
    TypeRole, button, card, column, dialog, refresh, set_look, text, text_field, virtual_list,
};

use crate::GLASS;
use crate::blend::matched;
use crate::model::glass_model;
use crate::tokens::{apple_colors, with_alpha};

fn input(dark: bool, density: Density) -> LookInput {
    LookInput::new(dark, density)
}

fn glass(dark: bool, density: Density) -> Theme {
    GLASS.theme(input(dark, density))
}

/// The theme for one display setting: Reduce Transparency, Increase Contrast or power saving.
fn glass_with(dark: bool, density: Density, flags: [bool; 3]) -> Theme {
    GLASS.theme(
        LookInput::new(dark, density)
            .with_reduce_transparency(flags[0])
            .with_increase_contrast(flags[1])
            .with_power_saving(flags[2]),
    )
}

const ROLES: [ColorRole; 16] = [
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
];

const fn rgb(r: u8, g: u8, b: u8) -> Rgba {
    Rgba(r, g, b, 255)
}

const fn c(r: u8, g: u8, b: u8, a: u8) -> Rgba {
    Rgba(r, g, b, a)
}

// Each table lists the colours in the order of `ROLES`.
const TOUCH_LIGHT: [Rgba; 16] = [
    c(242, 242, 247, 255),
    c(255, 255, 255, 255),
    c(209, 209, 214, 255),
    c(0, 0, 0, 255),
    c(60, 60, 67, 153),
    c(0, 136, 255, 255),
    c(255, 255, 255, 255),
    c(0, 113, 227, 179),
    c(198, 198, 200, 255),
    c(255, 56, 60, 255),
    c(0, 0, 0, 51),
    c(60, 60, 67, 74),
    c(118, 118, 128, 31),
    c(120, 120, 128, 41),
    c(0, 136, 255, 255),
    c(0, 113, 227, 255),
];
const TOUCH_DARK: [Rgba; 16] = [
    c(0, 0, 0, 255),
    c(28, 28, 30, 255),
    c(58, 58, 60, 255),
    c(255, 255, 255, 255),
    c(235, 235, 245, 153),
    c(0, 145, 255, 255),
    c(255, 255, 255, 255),
    c(0, 113, 227, 179),
    c(56, 56, 58, 255),
    c(255, 66, 69, 255),
    c(0, 0, 0, 122),
    c(84, 84, 88, 166),
    c(118, 118, 128, 61),
    c(120, 120, 128, 82),
    c(0, 145, 255, 255),
    c(0, 113, 227, 255),
];
const COMPACT_LIGHT: [Rgba; 16] = [
    c(236, 236, 236, 255),
    c(255, 255, 255, 255),
    c(120, 120, 128, 51),
    c(0, 0, 0, 216),
    c(0, 0, 0, 127),
    c(0, 136, 255, 255),
    c(255, 255, 255, 255),
    c(0, 113, 227, 179),
    c(231, 231, 232, 255),
    c(255, 56, 60, 255),
    c(0, 0, 0, 51),
    c(0, 0, 0, 26),
    c(118, 118, 128, 31),
    c(120, 120, 128, 41),
    c(0, 136, 255, 255),
    c(0, 113, 227, 255),
];
const COMPACT_DARK: [Rgba; 16] = [
    c(30, 30, 30, 255),
    c(50, 50, 50, 255),
    c(120, 120, 128, 92),
    c(255, 255, 255, 216),
    c(255, 255, 255, 140),
    c(0, 145, 255, 255),
    c(255, 255, 255, 255),
    c(0, 113, 227, 179),
    c(42, 42, 44, 255),
    c(255, 66, 69, 255),
    c(0, 0, 0, 122),
    c(255, 255, 255, 31),
    c(118, 118, 128, 61),
    c(120, 120, 128, 82),
    c(0, 145, 255, 255),
    c(0, 113, 227, 255),
];

fn assert_colors(theme: &Theme, expected: &[Rgba; 16], what: &str) {
    for (role, want) in ROLES.into_iter().zip(expected) {
        assert_draws(&theme.colors, role, *want, what);
    }
}

/// Size, line height as a multiple of the size, and weight of each type role, title first.
fn type_styles(theme: &Theme) -> [(f32, f32, u16); 5] {
    [
        TypeRole::Title,
        TypeRole::Headline,
        TypeRole::Body,
        TypeRole::Label,
        TypeRole::Caption,
    ]
    .map(|role| {
        let style = theme.type_scale.get(role);
        (style.size, style.line_height, style.weight)
    })
}

#[test]
fn touch_matches_the_iphone_table() {
    let (light, dark) = (glass(false, Density::Touch), glass(true, Density::Touch));
    assert_colors(&light, &TOUCH_LIGHT, "touch light");
    assert_colors(&dark, &TOUCH_DARK, "touch dark");
    let styles = [
        (34.0, 41.0 / 34.0, 700),
        (17.0, 22.0 / 17.0, 600),
        (17.0, 22.0 / 17.0, 400),
        (17.0, 22.0 / 17.0, 400),
        (13.0, 18.0 / 13.0, 400),
    ];
    assert_eq!(type_styles(&light), styles, "touch type");
    let controls = light.controls;
    assert_eq!(
        (
            controls.min_target,
            controls.control_height,
            controls.row_height,
            controls.border_width,
            controls.separator_width,
            controls.focus_ring_width,
            controls.focus_ring_offset,
            controls.focus_ring_gap,
        ),
        (44.0, 34.5, 44.0, 0.0, 0.5, 3.0, 0.0, false),
        "touch controls"
    );
    assert_eq!(controls.button_shape, ButtonShape::Capsule);
    assert_eq!(controls.toggle_shape, ToggleShape::Track);
    let radius = light.radius;
    assert_eq!(
        (radius.s, radius.m, radius.l),
        (8.0, 12.0, 26.0),
        "touch radii"
    );
}

#[test]
fn compact_matches_the_mac_table() {
    let (light, dark) = (
        glass(false, Density::Compact),
        glass(true, Density::Compact),
    );
    assert_colors(&light, &COMPACT_LIGHT, "compact light");
    assert_colors(&dark, &COMPACT_DARK, "compact dark");
    let styles = [
        (17.0, 22.0 / 17.0, 700),
        (13.0, 16.0 / 13.0, 700),
        (13.0, 16.0 / 13.0, 400),
        (13.0, 16.0 / 13.0, 400),
        (11.0, 14.0 / 11.0, 400),
    ];
    assert_eq!(type_styles(&light), styles, "compact type");
    let controls = light.controls;
    assert_eq!(
        (
            controls.min_target,
            controls.control_height,
            controls.row_height,
            controls.border_width,
            controls.separator_width,
            controls.focus_ring_width,
            controls.focus_ring_offset,
            controls.focus_ring_gap,
        ),
        (24.0, 24.0, 28.0, 0.5, 0.5, 3.0, 0.0, false),
        "compact controls"
    );
    assert_eq!(controls.button_shape, ButtonShape::Rounded(6.0));
    assert_eq!(controls.toggle_shape, ToggleShape::Track);
    let radius = light.radius;
    assert_eq!(
        (radius.s, radius.m, radius.l),
        (6.0, 12.0, 12.0),
        "compact radii"
    );
}

fn tokens_of(material: Material) -> GlassTokens {
    let Material::Glass(tokens) = material else {
        panic!("expected a glass material, got {material:?}");
    };
    tokens
}

/// The glass of `material` at the default level.
fn glass_of(material: Material) -> GlassStyle {
    tokens_of(material).anchors[2]
}

/// The bar, floating and sheet materials of `theme`.
const GLASS_ROLES: [MaterialRole; 3] = [
    MaterialRole::Bar,
    MaterialRole::Floating,
    MaterialRole::Sheet,
];

/// The bar, floating and sheet glass of `theme` at the default level.
fn glass_materials(theme: &Theme) -> [GlassStyle; 3] {
    GLASS_ROLES.map(|role| glass_of(theme.materials.get(role)))
}

/// The tokens of the bar, floating and sheet materials of `theme`.
fn glass_tokens(theme: &Theme) -> [GlassTokens; 3] {
    GLASS_ROLES.map(|role| tokens_of(theme.materials.get(role)))
}

#[test]
fn materials_match_the_glass_table() {
    for density in [Density::Touch, Density::Compact] {
        let light = glass_materials(&glass(false, density));
        let dark = glass_materials(&glass(true, density));
        // A bar and a floating control cast the model's shadow; a sheet its level's.
        for side in [light, dark] {
            assert!(side[0].shadow.is_some() && side[1].shadow.is_some());
            assert_eq!(side[2].shadow, None, "{density:?} sheet");
        }
        for (side, alpha) in [(light, 0.28), (dark, 0.41)] {
            assert_eq!(side[0].shadow.map(|s| s.alpha), Some(alpha), "{density:?}");
        }
        // Bars and floating controls share the regular tint; the sheet is the thickest.
        for (tokens, tint, outline, fallback) in [
            (
                light[0],
                c(255, 255, 255, 61),
                (0.5, 0.25, 0.5),
                c(246, 246, 248, 255),
            ),
            (
                light[1],
                c(255, 255, 255, 61),
                (0.5, 0.25, 0.5),
                c(246, 246, 248, 255),
            ),
            (
                light[2],
                c(255, 255, 255, 148),
                (0.5, 0.25, 0.5),
                c(246, 246, 248, 255),
            ),
            (
                dark[0],
                c(40, 40, 44, 41),
                (0.5, -0.25, 0.9),
                c(38, 38, 40, 255),
            ),
            (
                dark[1],
                c(40, 40, 44, 41),
                (0.5, -0.25, 0.9),
                c(38, 38, 40, 255),
            ),
            (
                dark[2],
                c(30, 30, 32, 143),
                (0.5, -0.25, 0.9),
                c(38, 38, 40, 255),
            ),
        ] {
            assert_eq!(tokens.tint, tint, "{density:?} tint");
            let dark = tokens.fallback == c(38, 38, 40, 255);
            let model = glass_model(dark, GlassMaterial::Regular, 0.5);
            assert_eq!(
                [tokens.small, tokens.large],
                model,
                "{density:?} the fitted model"
            );
            if let Some(shadow) = tokens.shadow {
                assert_eq!(
                    (shadow.dy_dp, shadow.sigma_dp),
                    (6.0, 16.0),
                    "{density:?} shadow"
                );
            }
            assert_eq!(tokens.border.0, 0.0, "{density:?} no line inside the edge");
            let line = tokens.outline.expect("a line outside it");
            assert_eq!(
                (line.sides_dp, line.ends_dp, line.alpha),
                outline,
                "{density:?} outline"
            );
            assert_eq!(tokens.fallback, fallback, "{density:?} fallback");
        }
    }
}

#[test]
fn card_is_a_plain_solid_surface() {
    for (dark, density) in [
        (false, Density::Touch),
        (true, Density::Touch),
        (false, Density::Compact),
        (true, Density::Compact),
    ] {
        let theme = glass(dark, density);
        assert_eq!(
            theme.materials.get(MaterialRole::Card),
            Material::Solid(ColorRole::Surface),
            "a grouped inset group has no glass, no border and no shadow token"
        );
    }
}

#[test]
fn compact_targets_meet_the_floor() {
    let touch = glass(false, Density::Touch).controls;
    let compact = glass(false, Density::Compact).controls;
    assert!(
        touch.min_target >= 44.0,
        "Touch floor, got {}",
        touch.min_target
    );
    assert!(
        compact.min_target >= 24.0,
        "Compact floor, got {}",
        compact.min_target
    );
    assert!(compact.control_height >= compact.min_target);
}

/// An sRGB byte in linear light, 0 to 1.
fn channel(v: u8) -> f64 {
    let c = f64::from(v) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The sRGB byte nearest to `light`: the inverse of [`channel`].
fn byte(light: f64) -> u8 {
    let c = if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round() as u8
}

fn luminance(color: Rgba) -> f64 {
    0.2126 * channel(color.0) + 0.7152 * channel(color.1) + 0.0722 * channel(color.2)
}

/// `top` laid over the opaque `base` with `mix`, channel by channel.
fn laid(top: Rgba, base: Rgba, mix: impl Fn(u8, u8, f64) -> u8) -> Rgba {
    let mix = |t, b| mix(t, b, f64::from(top.3) / 255.0);
    Rgba(
        mix(top.0, base.0),
        mix(top.1, base.1),
        mix(top.2, base.2),
        255,
    )
}

/// `top` over the opaque `base` as the renderer draws it: blended in linear light.
fn over(top: Rgba, base: Rgba) -> Rgba {
    laid(top, base, |t, b, alpha| {
        byte(channel(t) * alpha + channel(b) * (1.0 - alpha))
    })
}

/// `top` over the opaque `base` as Apple draws it: blended in sRGB.
fn apple_over(top: Rgba, base: Rgba) -> Rgba {
    laid(top, base, |t, b, alpha| {
        (f64::from(t) * alpha + f64::from(b) * (1.0 - alpha)).round() as u8
    })
}

/// The steps two opaque colours differ by, in the channel where they differ most.
fn steps_apart(a: Rgba, b: Rgba) -> u8 {
    let apart = [a.0.abs_diff(b.0), a.1.abs_diff(b.1), a.2.abs_diff(b.2)];
    apart.into_iter().max().unwrap_or(0)
}

/// The surface a see-through `role` is made for: the pane under the sidebar's text, and a card under
/// every other.
fn usual_surface(colors: &Colors, role: ColorRole) -> Rgba {
    match role {
        ColorRole::OnChrome | ColorRole::OnChromeMuted => colors.chrome,
        _ => colors.surface,
    }
}

/// Fails unless `role` is Apple's colour `want`: the very colour when that is opaque, and else one
/// that the renderer's linear blend draws to Apple's result, to one step of 255, on the surface
/// the role is made for.
fn assert_draws(colors: &Colors, role: ColorRole, want: Rgba, what: &str) {
    let got = colors.get(role);
    if want.3 == 255 {
        assert_eq!(got, want, "{what}: {role:?}");
        return;
    }
    let base = usual_surface(colors, role);
    let (drawn, apple) = (over(got, base), apple_over(want, base));
    assert!(
        steps_apart(drawn, apple) <= 1,
        "{what} {role:?}: {got:?} draws {drawn:?}, Apple {apple:?}"
    );
}

/// Every role that is see-through in Apple's design.
fn see_through(apple: &Colors) -> Vec<ColorRole> {
    ROLES
        .into_iter()
        .chain(OLD_ROLES)
        .chain(new_roles(Density::Touch, false).map(|(role, _)| role))
        .chain([
            ColorRole::DangerContainer,
            ColorRole::OnDangerContainer,
            ColorRole::Chrome,
            ColorRole::OnChrome,
            ColorRole::OnChromeMuted,
            ColorRole::SidebarSelected,
            ColorRole::OnSidebarSelected,
            ColorRole::SidebarIcon,
        ])
        .filter(|role| apple.get(*role).3 < 255)
        .collect()
}

#[test]
fn matched_colours_draw_the_srgb_blend() {
    let (white, card) = (rgb(255, 255, 255), rgb(50, 50, 50));
    // Apple's black at a half on white is the grey 127; blended in linear light it would be 187.
    assert_eq!(apple_over(c(0, 0, 0, 128), white), rgb(127, 127, 127));
    assert_eq!(over(c(0, 0, 0, 128), white), rgb(187, 187, 187));
    for (apple, base) in [
        (c(0, 0, 0, 128), white),
        (c(0, 0, 0, 1), white),
        (c(255, 255, 255, 254), card),
        (c(60, 60, 67, 153), white),
        // A channel of the colour is under the surface's and the others are over it.
        (c(0, 145, 255, 31), card),
        (c(0, 113, 227, 179), card),
        (c(255, 0, 0, 90), rgb(0, 0, 0)),
    ] {
        let drawn = over(matched(apple, base), base);
        let want = apple_over(apple, base);
        let apart = steps_apart(drawn, want);
        assert!(apart <= 1, "{apple:?} on {base:?}: {drawn:?}, not {want:?}");
    }
    let opaque = rgb(1, 2, 3);
    assert_eq!(matched(opaque, white), opaque);
    let same = c(50, 50, 50, 40);
    assert_eq!(matched(same, card), same, "nothing is drawn either way");
}

#[test]
fn every_see_through_colour_draws_apples_result() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let (colors, apple) = (
                glass(dark, density).colors,
                apple_colors(dark, density, None),
            );
            let what = format!("{density:?} dark={dark}");
            let roles = see_through(&apple);
            assert!(roles.len() > 10, "{what}");
            for role in roles {
                assert_draws(&colors, role, apple.get(role), &what);
            }
        }
    }
}

/// The contrast ratio of `text` on the opaque `background`, after alpha blending, as the `f64`
/// the tests' thresholds are written in.
fn contrast(text: Rgba, background: Rgba) -> f64 {
    f64::from(framebind_widgets::contrast_ratio(
        over(text, background),
        background,
    ))
}

/// The pairs below 4.5:1 that Apple's own colours make (the light secondary text, the accent as
/// text, the red as text) and the least ratio each may have, in a density and a theme. A pair
/// that falls under its recorded ratio fails, and so does a pair that is not here and falls
/// under 4.5:1. The ratios are the measured ones rounded down.
///
/// The maintainer accepted these pairs on 2026-12-09 ("match Apple, record
/// the rest"): Apple's blue and red stay as they are, and a Tonal button's label reads on the
/// lighter `Fill` grey, as Apple's bordered button does. The "accent/fill" pairs are measured on
/// the colour the theme's `Controls::tonal_fill` names, which is what the button draws, so a
/// look that moves the button's fill moves the pair with it.
/// The white label on a pressed filled button is a transient state and is listed too. The white
/// label on the danger fill is accepted too: Apple's `systemRed` as measured, 3.57:1 in light and
/// 3.43:1 in dark; its hover and pressed fills are the red at alpha 217 and 179 over `Surface`.
const EXCEPTIONS: [(Density, bool, &str, f64); 41] = [
    (Density::Touch, false, "on_primary/pressed", 2.91),
    (Density::Compact, false, "on_primary/pressed", 2.91),
    (Density::Touch, false, "muted/surface", 3.43),
    (Density::Touch, false, "muted/background", 3.32),
    (Density::Touch, false, "muted/fallback", 3.35),
    (Density::Touch, false, "accent/surface", 3.52),
    (Density::Touch, false, "accent/background", 3.15),
    (Density::Touch, false, "accent/fill", 3.03),
    (Density::Touch, false, "accent/fill on background", 2.75),
    (Density::Touch, false, "danger/surface", 3.56),
    (Density::Touch, false, "danger/background", 3.19),
    (Density::Touch, true, "accent/fill", 4.00),
    (Density::Compact, false, "muted/surface", 3.94),
    (Density::Compact, false, "muted/background", 3.84),
    (Density::Compact, false, "muted/fallback", 3.91),
    (Density::Compact, false, "accent/surface", 3.52),
    (Density::Compact, false, "accent/background", 2.97),
    (Density::Compact, false, "accent/fill", 3.03),
    (Density::Compact, false, "accent/fill on background", 2.59),
    (Density::Compact, false, "danger/surface", 3.56),
    (Density::Compact, false, "danger/background", 3.02),
    (Density::Compact, true, "accent/surface", 3.96),
    (Density::Compact, true, "accent/fill", 3.09),
    (Density::Compact, true, "accent/fill on background", 3.66),
    (Density::Compact, true, "danger/surface", 3.73),
    (Density::Touch, false, "on_danger/fill", 3.56),
    (Density::Touch, false, "on_danger/hover", 3.12),
    (Density::Touch, false, "on_danger/pressed", 2.63),
    (Density::Touch, true, "on_danger/fill", 3.43),
    (Density::Touch, true, "on_danger/hover", 4.36),
    (Density::Compact, false, "on_danger/fill", 3.56),
    (Density::Compact, false, "on_danger/hover", 3.12),
    (Density::Compact, false, "on_danger/pressed", 2.63),
    (Density::Compact, true, "on_danger/fill", 3.43),
    (Density::Compact, true, "on_danger/hover", 4.18),
    // The sidebar: a white label on Apple's own blue, and the light `secondaryLabel` on the pane.
    (Density::Touch, false, "on_selected/selected", 3.51),
    (Density::Touch, true, "on_selected/selected", 3.23),
    (Density::Compact, false, "on_selected/selected", 3.51),
    (Density::Compact, true, "on_selected/selected", 3.23),
    (Density::Touch, false, "muted/pane", 3.17),
    (Density::Compact, false, "muted/pane", 3.78),
];

fn recorded_ratio(density: Density, dark: bool, name: &str) -> Option<f64> {
    EXCEPTIONS
        .iter()
        .find(|(d, k, n, _)| *d == density && *k == dark && *n == name)
        .map(|(.., ratio)| *ratio)
}

/// Fails when `ratio` is under what the pair is allowed: its recorded ratio, or 4.5.
fn check_pair(density: Density, dark: bool, name: &str, ratio: f64) {
    match recorded_ratio(density, dark, name) {
        Some(recorded) => {
            assert!(
                ratio < 4.5,
                "{density:?} dark={dark} {name}: {ratio:.2} passes, unlist it"
            );
            assert!(
                ratio >= recorded,
                "{density:?} dark={dark} {name}: {ratio:.2} < recorded {recorded}"
            );
        }
        None => assert!(
            ratio >= 4.5,
            "{density:?} dark={dark} {name}: {ratio:.2} < 4.5"
        ),
    }
}

#[test]
fn text_pairs_meet_aa_contrast() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let theme = glass(dark, density);
            let t = theme.colors;
            let tonal = t.get(theme.controls.tonal_fill);
            let fill_on = |base: Rgba| over(tonal, base);
            // What the pane draws: the glass's opaque fallback.
            let pane = theme.materials.get(MaterialRole::Sidebar).fill(&t);
            let pairs = [
                ("on/surface", contrast(t.on_surface, t.surface)),
                ("on/background", contrast(t.on_surface, t.background)),
                ("muted/surface", contrast(t.on_surface_muted, t.surface)),
                (
                    "muted/background",
                    contrast(t.on_surface_muted, t.background),
                ),
                (
                    "on_primary/primary_fill",
                    contrast(t.on_primary, t.primary_fill),
                ),
                ("accent/surface", contrast(t.primary, t.surface)),
                ("accent/background", contrast(t.primary, t.background)),
                ("accent/fill", contrast(t.primary, fill_on(t.surface))),
                (
                    "accent/fill on background",
                    contrast(t.primary, fill_on(t.background)),
                ),
                ("danger/surface", contrast(t.danger, t.surface)),
                ("danger/background", contrast(t.danger, t.background)),
                (
                    "on_primary/pressed",
                    contrast(t.on_primary, over(t.primary_pressed, t.surface)),
                ),
                ("on_danger/fill", contrast(t.on_danger, t.danger_fill)),
                (
                    "on_danger/hover",
                    contrast(t.on_danger, over(t.danger_hover, t.surface)),
                ),
                (
                    "on_danger/pressed",
                    contrast(t.on_danger, over(t.danger_pressed, t.surface)),
                ),
                ("on/pane", contrast(t.on_chrome, pane)),
                ("muted/pane", contrast(t.on_chrome_muted, pane)),
                (
                    "on_selected/selected",
                    contrast(t.on_sidebar_selected, t.sidebar_selected),
                ),
            ];
            for (name, ratio) in pairs {
                check_pair(density, dark, name, ratio);
            }
        }
    }
}

/// How far the role that is furthest from Apple's result is from it, in steps of 255.
type Furthest = (u8, ColorRole);

/// The most steps of 255 that a see-through role is from Apple's result where it is not on a card:
/// on the page, and on the opaque fallback of a bar or a menu, each with the role that is furthest. No
/// see-through colour blends as Apple's on every surface. Before the colours were matched, the page
/// alone was up to 73 steps away.
const ELSEWHERE: [(Density, bool, Furthest, Furthest); 4] = [
    (
        Density::Touch,
        false,
        (3, ColorRole::PrimaryPressed),
        (2, ColorRole::PrimaryPressed),
    ),
    (
        Density::Touch,
        true,
        (19, ColorRole::AccentTintStrong),
        (5, ColorRole::AccentTintStrong),
    ),
    (
        Density::Compact,
        false,
        (4, ColorRole::PrimaryPressed),
        (2, ColorRole::PrimaryPressed),
    ),
    (
        Density::Compact,
        true,
        (11, ColorRole::AccentTintStrong),
        (5, ColorRole::AccentTintStrong),
    ),
];

#[test]
fn colours_stay_near_apples_off_the_card() {
    for (density, dark, page, bar) in ELSEWHERE {
        let theme = glass(dark, density);
        let (colors, apple) = (theme.colors, apple_colors(dark, density, None));
        let furthest = |base: Rgba| {
            see_through(&apple)
                .into_iter()
                .filter(|role| !matches!(role, ColorRole::OnChrome | ColorRole::OnChromeMuted))
                .map(|role| {
                    let drawn = over(colors.get(role), base);
                    (steps_apart(drawn, apple_over(apple.get(role), base)), role)
                })
                .fold(
                    (0, ColorRole::Scrim),
                    |far, at| if at.0 > far.0 { at } else { far },
                )
        };
        let fallback = glass_materials(&theme)[0].fallback;
        let found = (furthest(colors.background), furthest(fallback));
        assert_eq!(found, (page, bar), "{density:?} dark={dark}");
    }
}

#[test]
fn pane_colours_stay_near_apples() {
    // What is see-through on the sidebar's pane: a row's fills, and the icon of its header's button.
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let (colors, apple) = (
                glass(dark, density).colors,
                apple_colors(dark, density, None),
            );
            for role in [ColorRole::Hover, ColorRole::FillPressed, ColorRole::Icon] {
                let drawn = over(colors.get(role), colors.chrome);
                let apart = steps_apart(drawn, apple_over(apple.get(role), colors.chrome));
                assert!(
                    apart <= 3,
                    "{density:?} dark={dark} {role:?}: {apart} steps"
                );
            }
        }
    }
}

#[test]
fn hover_stays_short_of_the_press_everywhere() {
    // On the sidebar's pane, the page, a card and a bar. One exception, Apple's own: the dark pressed
    // grey at `Touch` is an opaque 58, which the hover reaches on a card and passes by a little on a
    // pane or a bar. A finger does not hover.
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let theme = glass(dark, density);
            let t = theme.colors;
            let bar = glass_materials(&theme)[0].fallback;
            for base in [t.chrome, t.background, t.surface, bar] {
                let step = |role| {
                    let drawn = over(t.get(role), base);
                    luminance(drawn) - luminance(base)
                };
                let (hover, press) = (step(ColorRole::Hover), step(ColorRole::FillPressed));
                let share = hover / press;
                let exempt = density == Density::Touch && dark;
                let most = if exempt { 1.3 } else { 0.95 };
                assert!(
                    share > 0.2 && share < most,
                    "{density:?} dark={dark} {base:?}: {share:.2}"
                );
            }
        }
    }
}

#[test]
fn danger_roles_are_apples_system_red() {
    // The fill is `systemRed` as measured, and white on it is a recorded exception (the
    // ratios are in `EXCEPTIONS`). Pressed and hover dim the fill with alpha, as the filled
    // button's pressed state does.
    for (dark, red) in [(false, rgb(255, 56, 60)), (true, rgb(255, 66, 69))] {
        for density in [Density::Touch, Density::Compact] {
            let t = glass(dark, density).colors;
            assert_eq!(t.danger_fill, red, "{density:?} dark={dark}");
            assert_eq!(t.danger_fill, t.danger, "the fill is the danger colour");
            for (role, alpha) in [
                (ColorRole::DangerHover, 217),
                (ColorRole::DangerPressed, 179),
            ] {
                assert_draws(&t, role, c(red.0, red.1, red.2, alpha), "dimmed");
            }
            assert_eq!(t.on_danger, rgb(255, 255, 255));
        }
    }
}

/// A notice's danger tone: its text, and its button's label, on the danger container, in
/// `systemRed`'s own family. Light: the red at 0.12 over white, with the red at 0.65 of its
/// value; dark: the dark red at 0.20 over the dark surface, with the red mixed 0.4 towards white.
/// Both are opaque, so the ratio is the same on every surface, and no exception is recorded.
#[test]
fn danger_containers_meet_aa_contrast() {
    let expected = [
        (false, rgb(255, 231, 232), rgb(166, 36, 39)),
        (true, rgb(73, 36, 38), rgb(255, 142, 143)),
    ];
    for (dark, container, text) in expected {
        for density in [Density::Touch, Density::Compact] {
            let t = glass(dark, density).colors;
            assert_eq!(
                (t.danger_container, t.on_danger_container),
                (container, text),
                "{density:?} dark={dark}"
            );
            let ratio = contrast(t.on_danger_container, t.danger_container);
            check_pair(density, dark, "on_danger_container/container", ratio);
        }
    }
}

#[test]
fn filled_button_pair_is_the_darker_blue() {
    for dark in [false, true] {
        let t = glass(dark, Density::Touch).colors;
        assert_eq!(t.primary_fill, Rgba(0, 113, 227, 255));
        let ratio = contrast(t.on_primary, t.primary_fill);
        assert!(
            (4.69..4.71).contains(&ratio),
            "white on the fill: {ratio:.2}"
        );
    }
}

#[test]
fn text_on_glass_fallback_meets_aa() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            for flags in [[false; 3], [false, true, false], [true, false, false]] {
                let theme = glass_with(dark, density, flags);
                for glass in glass_materials(&theme) {
                    let fallback = glass.fallback;
                    let on = contrast(theme.colors.on_surface, fallback);
                    check_pair(density, dark, "on/fallback", on);
                    let muted = contrast(theme.colors.on_surface_muted, fallback);
                    check_pair(density, dark, "muted/fallback", muted);
                }
            }
        }
    }
}

/// Whether `style` is opaque: its tint opaque, and the backdrop as it is at both sizes (no model).
fn style_is_opaque(style: &GlassStyle) -> bool {
    let bare = [style.small, style.large] == [GlassModel::IDENTITY; 2];
    style.tint.3 == 255 && bare && style.shadow.is_none() && style.outline.is_none()
}

/// Whether every glass material of `theme` is opaque at every level.
fn is_opaque(theme: &Theme) -> bool {
    glass_tokens(theme)
        .iter()
        .all(|t| t.anchors.iter().all(style_is_opaque))
}

#[test]
fn reduce_transparency_makes_glass_frosted() {
    // Frostier glass, as Apple describes its own, that the level does not
    // move.
    for dark in [false, true] {
        for density in [Density::Touch, Density::Compact] {
            let reduced = glass_with(dark, density, [true, false, false]);
            assert!(!is_opaque(&reduced), "dark {dark}: still glass");
            for t in glass_tokens(&reduced) {
                assert_eq!(t.anchors, [t.anchors[2]; 5], "one level");
                // Regular's most tinted anchor, blurred by 34 dp, with no sharp read.
                let tinted = glass_model(dark, GlassMaterial::Regular, 1.0);
                let g = t.anchors[2];
                for (m, anchor) in [(g.small, tinted[0]), (g.large, tinted[1])] {
                    assert_eq!((m.tone, m.lens), (anchor.tone, anchor.lens), "{g:?}");
                    assert_eq!((m.blur_dp, m.mix), (34.0, [0.0; 2]), "a wide blur");
                }
            }
        }
    }
}

#[test]
fn blur_unavailable_makes_look_opaque() {
    for dark in [false, true] {
        for density in [Density::Touch, Density::Compact] {
            for reduce in [false, true] {
                let input = LookInput::new(dark, density).with_reduce_transparency(reduce);
                let none = GLASS.theme(input.with_backdrop_blur_available(false));
                assert!(is_opaque(&none), "dark {dark} {density:?} reduce {reduce}");
                // As with power saving: the same opaque surfaces.
                let saving = glass_with(dark, density, [reduce, false, true]);
                assert_eq!(glass_tokens(&none), glass_tokens(&saving));
            }
        }
    }
}

/// The five tones a style's anchors give `grey`, 0 to 255, on a small surface.
fn greys(tokens: &GlassTokens, grey: f32) -> [f32; 5] {
    tokens.anchors.map(|style| {
        let [q0, q1, q2, _] = style.small.tone;
        let y = grey / 255.0;
        255.0 * (q0 + q1 * y + q2 * y * y)
    })
}

#[test]
fn inactive_window_draws_apples_inactive_glass() {
    // Greys 0, 85, 170 and 255 under macOS 27.3's glass in an inactive window at the slider's 0, 0.5
    // and 1, read off the captures the tables were fitted to.
    type Rows = [[f32; 4]; 3];
    let regular: [(bool, Rows); 2] = [
        (
            true,
            [
                [20.0, 97.0, 151.0, 180.0],
                [21.0, 97.0, 151.0, 180.0],
                [26.0, 65.0, 91.0, 106.0],
            ],
        ),
        (
            false,
            [
                [102.0, 149.0, 193.0, 236.0],
                [133.0, 170.0, 206.0, 240.0],
                [179.0, 202.0, 224.0, 246.0],
            ],
        ),
    ];
    for (dark, rows) in regular {
        let input = input(dark, Density::Touch).with_window_active(false);
        let theme = GLASS.theme(input);
        assert!(!is_opaque(&theme), "dark {dark}: still glass");
        for tokens in glass_tokens(&theme) {
            for (i, grey) in [0.0, 85.0, 170.0, 255.0].into_iter().enumerate() {
                let drawn = greys(&tokens, grey);
                for (row, anchor) in rows.iter().zip([0, 2, 4]) {
                    let off = (drawn[anchor] - row[i]).abs();
                    assert!(
                        off <= 2.0,
                        "dark {dark}, grey {grey}, anchor {anchor}: {off}"
                    );
                }
            }
        }
    }
}

#[test]
fn inactive_glass_has_no_lens_light_or_shadow() {
    for dark in [false, true] {
        for material in [
            GlassMaterial::Regular,
            GlassMaterial::Clear,
            GlassMaterial::Blur,
        ] {
            let input = input(dark, Density::Touch).with_glass_material(material);
            let active = glass_tokens(&GLASS.theme(input));
            let inactive = glass_tokens(&GLASS.theme(input.with_window_active(false)));
            for (tokens, active) in inactive.iter().zip(&active) {
                for (style, active) in tokens.anchors.iter().zip(&active.anchors) {
                    assert_eq!((style.shadow, style.fallback), (None, active.fallback));
                    for m in [style.small, style.large] {
                        assert_eq!((m.lens, m.mix), ([(0.0, 0.0); 2], [0.0; 2]));
                        assert_eq!((m.rim.line, m.rim.glow), ([0.0; 2], [0.0; 2]));
                        assert!(m.blur_dp >= 5.0, "{m:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn display_settings_beat_an_inactive_window() {
    for flags in [
        [true, false, false],
        [false, true, false],
        [false, false, true],
    ] {
        let input = LookInput::new(true, Density::Compact)
            .with_reduce_transparency(flags[0])
            .with_increase_contrast(flags[1])
            .with_power_saving(flags[2]);
        let inactive = GLASS.theme(input.with_window_active(false));
        let active = GLASS.theme(input);
        assert_eq!(inactive.materials, active.materials, "{flags:?}");
        // The accents go grey whatever the settings are.
        let fill = |theme: &Theme| theme.colors.primary_fill;
        assert_ne!(fill(&inactive), fill(&active), "{flags:?}");
    }
}

// ---- the accents of an inactive window ----

/// Every role a table of these tests names.
fn known_roles(density: Density, dark: bool) -> Vec<ColorRole> {
    let new = new_roles(density, dark).map(|(role, _)| role);
    let rest = [
        ColorRole::DangerContainer,
        ColorRole::OnDangerContainer,
        ColorRole::Chrome,
        ColorRole::OnChrome,
        ColorRole::OnChromeMuted,
        ColorRole::SidebarSelected,
        ColorRole::OnSidebarSelected,
        ColorRole::SidebarIcon,
    ];
    OLD_ROLES.into_iter().chain(new).chain(rest).collect()
}

/// `look`'s theme in a window that is not the active one.
fn inactive(look: Look, dark: bool, density: Density) -> Theme {
    look.theme(input(dark, density).with_window_active(false))
}

/// Behind a sheet or a panel, which took the keyboard, AppKit keeps the window's glass and takes the
/// accent from its controls.
#[test]
fn a_window_behind_a_sheet_keeps_its_glass_only() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let active = glass(dark, density);
            let behind = GLASS.theme(input(dark, density).with_window_focused(false));
            assert_eq!(behind.materials, active.materials, "the glass stays");
            let away = inactive(GLASS, dark, density);
            assert_eq!(behind.colors, away.colors, "the controls' greys");
            assert_eq!(behind.controls, away.controls);
            assert_ne!(behind.materials, away.materials);
        }
    }
}

/// `Primary`, the accent as text and as an icon, stays: AppKit leaves it alone (measured on macOS
/// 26.6).
#[test]
fn inactive_window_keeps_the_accent_as_text_alone() {
    // An app's green: a role that follows the accent differs from the look's blue.
    let accented = GLASS.with_accent(Accent::new(rgb(0, 120, 60), rgb(120, 240, 180)));
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let active = [GLASS, accented].map(|l| l.theme(input(dark, density)).colors);
            let calm = [GLASS, accented].map(|l| inactive(l, dark, density).colors);
            for role in known_roles(density, dark) {
                let what = format!("{density:?} dark={dark} {role:?}");
                if role == ColorRole::Primary {
                    let both = [0, 1].map(|n: usize| calm[n].get(role));
                    assert_eq!(both, [0, 1].map(|n: usize| active[n].get(role)), "{what}");
                    continue;
                }
                let grey = calm[0].get(role);
                assert_eq!(calm[1].get(role), grey, "{what}: one grey for every accent");
                if active[0].get(role) != active[1].get(role) {
                    assert!(grey.0 == grey.1 && grey.1 == grey.2, "{what}: {grey:?}");
                }
            }
        }
    }
}

/// The roles an inactive window changes; every other one keeps its colour.
const CALMED: [ColorRole; 17] = [
    ColorRole::OnPrimary,
    ColorRole::PrimaryPressed,
    ColorRole::Focus,
    ColorRole::PrimaryFill,
    ColorRole::DangerFill,
    ColorRole::DangerHover,
    ColorRole::DangerPressed,
    ColorRole::OnDanger,
    ColorRole::ControlAccent,
    ColorRole::SwitchOn,
    ColorRole::AccentTint,
    ColorRole::AccentTintStrong,
    ColorRole::ChipOn,
    ColorRole::OnChipOn,
    ColorRole::SidebarSelected,
    ColorRole::OnSidebarSelected,
    ColorRole::SidebarIcon,
];

/// The labels among them, in the colour of text on the grey.
const LABELS: [ColorRole; 4] = [
    ColorRole::OnPrimary,
    ColorRole::OnDanger,
    ColorRole::OnChipOn,
    ColorRole::OnSidebarSelected,
];

#[test]
fn inactive_window_changes_the_calmed_roles_only() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let (active, calm) = (glass(dark, density), inactive(GLASS, dark, density));
            for role in known_roles(density, dark) {
                let moved = active.colors.get(role) != calm.colors.get(role);
                // The iPhone's dark theme has a white label on the blue and on the grey.
                let same_white = density == Density::Touch && dark && LABELS.contains(&role);
                let wanted = CALMED.contains(&role) && !same_white;
                assert_eq!(moved, wanted, "{density:?} dark={dark}: {role:?}");
            }
            // `unemphasizedSelectedContentBackgroundColor`.
            let grey = if dark {
                rgb(70, 70, 70)
            } else {
                rgb(220, 220, 220)
            };
            let t = calm.colors;
            assert_eq!([t.sidebar_selected, t.accent_tint], [grey; 2]);
            assert_eq!(t.chip_on, grey);
            assert_eq!(t.danger_fill, t.primary_fill, "one bezel for every button");
            assert_eq!(t.on_danger, t.on_primary, "and one label");
            assert_eq!(t.focus.3, 0, "no focus ring");
            assert_eq!(calm.type_scale, active.type_scale);
            assert_eq!(calm.levels, active.levels);
            let recoloured = active
                .controls
                .with_tinted_ink(ColorRole::OnSurface)
                .with_accent_fill(ColorRole::ControlAccent);
            assert_eq!(calm.controls, recoloured, "nothing moves");
        }
    }
}

/// What AppKit draws in a window without the keyboard, from the pixels of its own controls on macOS
/// 26.6 (2026-12-27): on its white window in light, on its 46, 46, 46 one in dark.
#[test]
fn inactive_buttons_are_app_kits_plain_bezel() {
    for (dark, page, bezel) in [(false, 255, 236), (true, 50, 66)] {
        let t = inactive(GLASS, dark, Density::Compact).colors;
        assert_eq!(t.surface, rgb(page, page, page));
        for fill in [t.primary_fill, t.danger_fill] {
            let drawn = over(fill, t.surface);
            let off = [drawn.0, drawn.1, drawn.2].map(|c| c.abs_diff(bezel));
            assert!(off.iter().all(|d| *d <= 1), "dark={dark}: {drawn:?}");
        }
    }
}

/// The pairs under `least`, one line each.
fn too_low(what: &str, pairs: &[(&str, Rgba, Rgba)], least: f64) -> Vec<String> {
    pairs
        .iter()
        .map(|(name, a, b)| (name, contrast(*a, *b)))
        .filter(|(_, ratio)| *ratio < least)
        .map(|(name, ratio)| format!("{what} {name}: {ratio:.2} < {least}"))
        .collect()
}

#[test]
fn inactive_window_stays_readable() {
    let mut failures = Vec::new();
    for density in [Density::Touch, Density::Compact] {
        // In both themes, with and without Increase Contrast.
        for (dark, strong) in [(false, false), (true, false), (false, true), (true, true)] {
            let what = format!("{density:?} dark={dark} strong={strong}");
            let input = LookInput::new(dark, density).with_increase_contrast(strong);
            let theme = GLASS.theme(input.with_window_active(false));
            let t = theme.colors;
            let tonal = t.get(theme.controls.tonal_fill);
            let tinted = t.get(theme.controls.tinted_ink);
            // A field draws its selection in the accent's fill at this alpha.
            let selection = with_alpha(t.get(theme.controls.accent_fill), 0x55);
            let card = |fill| over(fill, t.surface);
            let page = |fill| over(fill, t.background);
            // The accent as text keeps its colour and its recorded ratios
            // (`text_pairs_meet_aa_contrast`).
            let text = [
                ("on_primary/fill", t.on_primary, card(t.primary_fill)),
                (
                    "on_primary/fill on page",
                    t.on_primary,
                    page(t.primary_fill),
                ),
                ("on_primary/pressed", t.on_primary, card(t.primary_pressed)),
                (
                    "on_primary/pressed on page",
                    t.on_primary,
                    page(t.primary_pressed),
                ),
                ("on_danger/hover", t.on_danger, card(t.danger_hover)),
                ("on_danger/pressed", t.on_danger, page(t.danger_pressed)),
                ("on_chip_on/chip_on", t.on_chip_on, t.chip_on),
                (
                    "on_selected/selected",
                    t.on_sidebar_selected,
                    t.sidebar_selected,
                ),
                ("on/pane", t.on_chrome, t.chrome),
                ("on/selection", t.on_surface, card(selection)),
                ("tinted/tonal", tinted, card(tonal)),
                ("tinted/tonal on page", tinted, page(tonal)),
                ("tinted/selected row", tinted, t.accent_tint),
                ("on/selected row", t.on_surface, t.accent_tint),
                ("on/pressed row", t.on_surface, t.accent_tint_strong),
            ];
            failures.extend(too_low(&what, &text, 4.5));
            let edges = [
                ("control/surface", t.control_accent, t.surface),
                ("control/background", t.control_accent, t.background),
                ("switch_on/surface", t.switch_on, t.surface),
                ("switch_on/background", t.switch_on, t.background),
                ("knob/switch_on", t.switch_knob, t.switch_on),
                ("mark/control", t.on_primary, t.control_accent),
                ("mark/pressed", t.on_primary, card(t.primary_pressed)),
                ("icon/pane", t.sidebar_icon, t.chrome),
            ];
            failures.extend(too_low(&what, &edges, 3.0));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn reduce_transparency_beats_the_material() {
    for dark in [false, true] {
        let reduced = |material| {
            let input = LookInput::new(dark, Density::Touch).with_reduce_transparency(true);
            glass_tokens(&GLASS.theme(input.with_glass_material(material)))
        };
        let regular = reduced(GlassMaterial::Regular);
        assert_eq!(reduced(GlassMaterial::Clear), regular, "dark {dark}");
        assert_eq!(reduced(GlassMaterial::Blur), regular, "dark {dark}");
    }
}

#[test]
fn glass_sidebar_matches_the_mac_table() {
    for density in [Density::Touch, Density::Compact] {
        for (dark, pane, tint, edge, blue) in [
            (
                false,
                rgb(231, 231, 232),
                c(226, 226, 229, 128),
                c(0, 0, 0, 18),
                rgb(0, 136, 255),
            ),
            (
                true,
                rgb(37, 38, 40),
                c(46, 47, 50, 115),
                c(0, 0, 0, 71),
                rgb(0, 145, 255),
            ),
        ] {
            let what = format!("{density:?} dark={dark}");
            let theme = glass(dark, density);
            let t = theme.colors;
            assert_eq!(t.chrome, pane, "{what}: the window matches the pane");
            // The label colours as Apple draws them on the pane, opaque: they are on it alone.
            let apple = apple_colors(dark, density, None);
            assert_eq!(t.on_chrome, apple_over(apple.on_surface, pane), "{what}");
            let muted = apple_over(apple.on_surface_muted, pane);
            assert_eq!(t.on_chrome_muted, muted, "{what}");
            assert_eq!(t.sidebar_icon, blue, "{what}: the accent");
            assert_eq!(t.sidebar_selected, blue, "{what}: Apple's blue");
            assert_eq!(t.on_sidebar_selected, rgb(255, 255, 255), "{what}");
            let g = glass_of(theme.materials.get(MaterialRole::Sidebar));
            assert_eq!((g.tint, g.fallback), (tint, pane), "{what}");
            let model = glass_model(dark, GlassMaterial::Regular, 0.5);
            assert_eq!(
                ([g.small, g.large], g.border),
                (model, (0.5, edge)),
                "{what}"
            );
            let s = theme.controls.sidebar;
            assert_eq!(
                [
                    s.width,
                    s.row_height,
                    s.row_radius,
                    s.row_inset,
                    s.pane_inset,
                    s.content_inset,
                    s.content_radius,
                    s.pane_radius,
                ],
                [236.0, 28.0, 8.0, 10.0, 8.0, 0.0, 0.0, 8.0],
                "{what}"
            );
            assert_eq!(s.hover, (ColorRole::Hover, 1.0));
            assert!(!s.selected_lift, "a blue row casts no shadow");
            for flags in [[false, true, false], [false, false, true]] {
                let solid = glass_with(dark, density, flags);
                let g = glass_of(solid.materials.get(MaterialRole::Sidebar));
                assert_eq!((g.tint, g.fallback), (pane, pane), "{what}");
                assert!(style_is_opaque(&g), "{what}: no model");
            }
            let frosted = glass_with(dark, density, [true, false, false]);
            let g = glass_of(frosted.materials.get(MaterialRole::Sidebar));
            assert_eq!(
                (g.large.blur_dp, g.fallback),
                (34.0, pane),
                "{what}: frosted"
            );
        }
    }
}

#[test]
fn sidebar_row_rings_meet_three_to_one() {
    // The row is filled with the accent, which the ring of every other control is drawn in: on
    // this row the ring takes the label's white.
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let theme = glass(dark, density);
            let t = theme.colors;
            let selected = contrast(t.on_sidebar_selected, t.sidebar_selected);
            check_new(density, dark, "ring/selected row", selected, 3.0);
            let ring = t.get(theme.controls.sidebar.focus_role);
            let wanted = if dark { t.primary } else { rgb(0, 113, 227) };
            assert_eq!(ring, wanted, "{density:?} dark={dark}");
            let other = contrast(ring, t.chrome);
            check_new(density, dark, "ring/pane", other, 3.0);
        }
    }
}

#[test]
fn menu_highlight_meets_three_to_one() {
    // The item of a field's menu that the keys are on: a border in `Focus` on the sheet.
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let theme = glass(dark, density);
            let sheet = theme.materials.get(MaterialRole::Sheet).fill(&theme.colors);
            let ratio = contrast(theme.colors.focus, sheet);
            assert!(ratio >= 3.0, "{density:?} dark={dark}: {ratio}");
        }
    }
}

#[test]
fn power_saving_makes_glass_opaque() {
    for dark in [false, true] {
        for density in [Density::Touch, Density::Compact] {
            let saving = glass_with(dark, density, [false, false, true]);
            assert!(is_opaque(&saving), "dark {dark} {density:?}");
        }
    }
}

#[test]
fn increase_contrast_adds_the_glass_border() {
    for dark in [false, true] {
        let edge = if dark {
            Rgba(255, 255, 255, 115)
        } else {
            Rgba(0, 0, 0, 115)
        };
        let normal = glass(dark, Density::Touch);
        for flags in [[false, true, false], [true, true, false]] {
            let theme = glass_with(dark, Density::Touch, flags);
            assert!(is_opaque(&theme), "Increase Contrast draws no glass");
            for (g, plain) in glass_materials(&theme)
                .into_iter()
                .zip(glass_materials(&normal))
            {
                assert_eq!(g.border, (1.0, edge), "dark {dark} {flags:?}");
                assert_eq!(g.fallback, plain.fallback, "the fill does not change");
            }
        }
    }
}

#[test]
fn the_accent_reaches_the_accent_roles() {
    let accent = Accent::new(Rgba(10, 20, 30, 255), Rgba(40, 50, 60, 255));
    let look = GLASS.with_accent(accent);
    for (dark, color) in [(false, accent.light), (true, accent.dark)] {
        let colors = look.theme(input(dark, Density::Touch)).colors;
        let Rgba(r, g, b, _) = color;
        assert_eq!(colors.get(ColorRole::Primary), color);
        assert_eq!(colors.get(ColorRole::PrimaryFill), color);
        assert_eq!(colors.get(ColorRole::Focus), Rgba(r, g, b, 255));
        // An accent's pressed fill moves away from its label, opaque (Apple's blue's is at 0.7).
        let pressed = framebind_widgets::pressed_accent(color);
        assert_draws(&colors, ColorRole::PrimaryPressed, pressed, "pressed");
        assert_eq!(colors.get(ColorRole::OnPrimary), Rgba(255, 255, 255, 255));
        assert_eq!(colors.get(ColorRole::SidebarSelected), color);
        assert_eq!(colors.get(ColorRole::SidebarIcon), color);
    }
}

/// An app of the gallery's Home with the Glass look, at `density`, in a viewport of `width_px`
/// at `scale`.
fn home(density: Density, width_px: u32, scale: f32) -> TestApp {
    let config = TestAppConfig {
        width_px,
        // Tall, so the whole page is in the accessibility tree without scrolling.
        height_px: 9000,
        scale,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, || gallery_with_looks(GLASS, GLASS, Layout::Glass));
    app.app_mut().set_density(density);
    app.settle();
    app
}

/// A narrow phone viewport and a wide window of 960 dp.
const VIEWPORTS: [(u32, f32); 2] = [(1080, 2.75), (1920, 2.0)];

/// The node the page shows: a wide `Compact` window's sidebar names the same pages at its start, so
/// of two nodes the one further in.
fn on_page(app: &mut TestApp, find: &Finder) -> framebind_test::FoundNode {
    let found = app.nodes(find).into_iter();
    let further = |a: &framebind_test::FoundNode, b: &framebind_test::FoundNode| {
        a.bounds_dp.x0.total_cmp(&b.bounds_dp.x0)
    };
    found.max_by(further).expect("the page shows it")
}

/// Opens the page `name` from the sidebar of a `Compact` gallery, which a narrow window shows over the
/// page from its button. The home screen lists the pages too, after the sidebar.
fn open_from_sidebar(app: &mut TestApp, name: &str) {
    if !app.shows(&Finder::label("Gallery").and_role(Role::List)) {
        app.tap(&Finder::label("Sidebar").and_role(Role::Button));
        app.settle();
    }
    let rows = app.nodes(&Finder::label(name).and_role(Role::ListItem));
    let (x, y) = rows[0].middle_dp();
    app.tap_at(x, y);
}

fn height_of(app: &mut TestApp, label: &str) -> f64 {
    let bounds = on_page(app, &Finder::label(label)).bounds_dp;
    bounds.y1 - bounds.y0
}

#[test]
fn home_headings_follow_the_mac_scale() {
    for (width_px, scale) in VIEWPORTS {
        let mut app = home(Density::Compact, width_px, scale);
        // The large title is Display, 26 dp on a 32 dp line. (The Title line of this check moved
        // with the Type card to the Widgets page, and the Headline line to
        // `compact_text_roles_take_mac_lines`: the Glass home has no Headline, its "Counter" is
        // a section label.)
        let title = height_of(&mut app, "Gallery");
        assert!((title - 32.0).abs() < 0.01, "Display: {title}");
    }
}

#[test]
fn compact_text_roles_take_mac_lines() {
    for (width_px, scale) in VIEWPORTS {
        let config = TestAppConfig {
            width_px,
            scale,
            ..TestAppConfig::default()
        };
        // Headline, Body, Label and Caption have no node of their own on Home, so a named text
        // of each role stands for them, in the look at `Compact`.
        let mut app = TestApp::from_config(config, || {
            set_look(GLASS);
            column((
                text("zero").style(TypeRole::Headline).name("headline"),
                text("one").style(TypeRole::Body).name("body"),
                text("two").style(TypeRole::Label).name("label"),
                text("three").style(TypeRole::Caption).name("caption"),
            ))
        });
        app.app_mut().set_density(Density::Compact);
        app.settle();
        // 13 dp on a 16 dp line, 13 dp on 16, 13 dp on 16, and 11 dp on 14.
        for (label, line) in [
            ("headline", 16.0),
            ("body", 16.0),
            ("label", 16.0),
            ("caption", 14.0),
        ] {
            let got = height_of(&mut app, label);
            assert!((got - line).abs() < 0.01, "{label}: {got}");
        }
    }
}

#[test]
fn home_buttons_are_24_dp_tall() {
    for (width_px, scale) in VIEWPORTS {
        let mut app = home(Density::Compact, width_px, scale);
        for label in ["Add one", "Reset"] {
            let height = height_of(&mut app, label);
            assert!((height - 24.0).abs() < 0.01, "{label}: {height}");
        }
    }
}

#[test]
fn home_buttons_are_34_5_dp_tall_on_touch() {
    // A button draws at the look's control height, as Apple's 34.5 pt button does, and is tapped
    // over the 44 dp target through a hit outset.
    for (width_px, scale) in VIEWPORTS {
        let mut app = home(Density::Touch, width_px, scale);
        let height = height_of(&mut app, "Add one");
        assert!((height - 34.5).abs() < 0.01, "got {height}");
    }
}

#[test]
fn home_theme_control_is_32_dp_on_touch_and_24_on_compact() {
    for (width_px, scale) in VIEWPORTS {
        for (density, want) in [(Density::Touch, 32.0), (Density::Compact, 24.0)] {
            let mut app = home(density, width_px, scale);
            let height = height_of(&mut app, "Theme choice");
            assert!((height - want).abs() < 0.01, "{density:?}: {height}");
        }
    }
}

/// Whether the dp box `inner` lies inside the px box `outer` (`[x, y, w, h]`) at `scale`.
fn holds(outer: [f32; 4], inner: &framebind_test::FoundNode, scale: f32) -> bool {
    let [x, y, w, h] = outer.map(|v| f64::from(v / scale));
    let b = inner.bounds_dp;
    b.x0 >= x - 0.5 && b.y0 >= y - 0.5 && b.x1 <= x + w + 0.5 && b.y1 <= y + h + 0.5
}

#[test]
fn glass_home_groups_take_the_group_radius() {
    for (density, radius) in [(Density::Touch, 26.0), (Density::Compact, 12.0)] {
        for (width_px, scale) in VIEWPORTS {
            let mut app = home(density, width_px, scale);
            let groups: Vec<[f32; 4]> = testing::instances(app.scene())
                .quads
                .iter()
                .filter(|q| q.radii == [radius * scale; 4])
                .map(|q| q.bounds)
                .collect();
            // The Counter group holds Add one, the Appearance group the theme control, the
            // Pages group the List row: each in a group of the group radius.
            for label in ["Add one", "Theme choice", "List"] {
                let node = on_page(&mut app, &Finder::label(label));
                assert!(
                    groups.iter().any(|g| holds(*g, &node, scale)),
                    "{density:?} at {width_px} px: {label} in a group of radius {radius}"
                );
            }
        }
    }
}

#[test]
fn glass_pages_rows_draw_their_tile_roles() {
    // The five system colours in turn, in the order of the gallery's pages.
    let table = [
        ("List", ColorRole::TileBlue),
        ("Lists", ColorRole::TileOrange),
        ("Gestures", ColorRole::TilePurple),
        ("Motion", ColorRole::TileIndigo),
        ("Text", ColorRole::TileGreen),
        ("Fields", ColorRole::TileBlue),
        ("Plugins", ColorRole::TileOrange),
        ("Drawing", ColorRole::TilePurple),
        ("Widgets", ColorRole::TileIndigo),
        ("Lab", ColorRole::TileGreen),
    ];
    let (width_px, scale) = VIEWPORTS[0];
    for dark in [false, true] {
        let mut app = home(Density::Touch, width_px, scale);
        app.app_mut().set_system_dark(dark);
        app.settle();
        let colors = glass(dark, Density::Touch).colors;
        let quads = testing::instances(app.scene()).quads;
        for (title, role) in table {
            let row = app.node(&Finder::label(title).and_role(Role::ListItem));
            let fill = to_linear_premul(colors.get(role));
            let b = row.bounds_dp;
            let in_row = |q: &&framebind_render::instances::QuadInstance| {
                let [x, y, w, h] = q.bounds.map(|v| f64::from(v / scale));
                x >= b.x0 && y >= b.y0 && x + w <= b.x1 && y + h <= b.y1
            };
            let tiles: Vec<_> = quads.iter().filter(in_row).map(|q| q.fill).collect();
            assert!(
                tiles.contains(&fill),
                "dark={dark}: the {title} row draws its tile in {role:?}"
            );
        }
    }
}

#[test]
fn wide_home_draws_the_glass_sidebar() {
    let (width_px, scale) = VIEWPORTS[1];
    for dark in [false, true] {
        let mut app = home(Density::Compact, width_px, scale);
        app.app_mut().set_system_dark(dark);
        app.settle();
        let theme = glass(dark, Density::Compact);
        let pane = glass_of(theme.materials.get(MaterialRole::Sidebar));
        let (style, fill) = (theme.controls.sidebar, to_linear_premul(pane.fallback));
        let drawn = testing::instances(app.scene());
        let quads = drawn.quads;
        let found: Vec<_> = drawn
            .glass
            .iter()
            .filter(|g| g.fallback == fill && g.bounds[2] == style.width * scale)
            .collect();
        assert_ne!(
            found[0].tone,
            [0.0, 1.0, 0.0, 1.0],
            "the model, dark {dark}"
        );
        assert_eq!(found.len(), 1, "one pane, dark {dark}");
        assert_eq!(found[0].bounds[0], style.pane_inset * scale);
        assert_eq!(found[0].radii, [style.pane_radius * scale; 4]);
        assert_eq!(found[0].border_width, 0.5 * scale);
        // The selected row is Apple's blue, with no shadow.
        let blue = to_linear_premul(theme.colors.sidebar_selected);
        let row = app.nodes(&Finder::label("Home"))[0].bounds_dp;
        assert!(
            quads
                .iter()
                .any(|q| q.fill == blue && q.bounds[1] == row.y0 as f32 * scale)
        );
        assert!(
            testing::instances(app.scene())
                .shadows
                .iter()
                .all(|s| { s.bounds[0] > (style.width + 2.0 * style.pane_inset) * scale })
        );
    }
}

#[test]
fn glass_tab_pages_groups_take_the_group_radius() {
    // A control of each page and the role it is found by: on the Pages page two rows, on the
    // Fields page the first form row's field and the last one's, on the Lab page the Look
    // control's segment and the first report row.
    let pages = [
        ("Pages", [("List", Role::ListItem), ("Lab", Role::ListItem)]),
        (
            "Fields",
            [("Name", Role::TextInput), ("Search", Role::TextInput)],
        ),
        (
            "Lab",
            [("Glass", Role::RadioButton), ("UI thread", Role::ListItem)],
        ),
    ];
    for (density, radius) in [(Density::Touch, 26.0), (Density::Compact, 12.0)] {
        for (width_px, scale) in VIEWPORTS {
            for (tab, controls) in pages {
                let sidebar = density == Density::Compact;
                // The Pages page is a tab's: the sidebar lists the pages itself.
                if sidebar && tab == "Pages" {
                    continue;
                }
                let mut app = home(density, width_px, scale);
                if sidebar {
                    open_from_sidebar(&mut app, tab);
                } else {
                    app.tap(&Finder::label(tab).and_role(Role::Tab));
                }
                app.settle();
                let groups: Vec<[f32; 4]> = testing::instances(app.scene())
                    .quads
                    .iter()
                    .filter(|q| q.radii == [radius * scale; 4])
                    .map(|q| q.bounds)
                    .collect();
                for (label, role) in controls {
                    let node = on_page(&mut app, &Finder::label(label).and_role(role));
                    assert!(
                        groups.iter().any(|g| holds(*g, &node, scale)),
                        "{density:?} at {width_px} px, {tab}: {label} in a group of radius {radius}"
                    );
                }
            }
        }
    }
}

#[test]
fn segmented_tokens_follow_the_design() {
    for (density, track, padding_x) in
        [(Density::Touch, 32.0, 14.0), (Density::Compact, 24.0, 10.0)]
    {
        let style = glass(false, density).controls.segmented;
        assert_eq!(
            (
                style.track_height,
                style.thumb_inset,
                style.gap,
                style.label_padding
            ),
            (track, 2.0, 0.0, padding_x),
            "{density:?}"
        );
        assert_eq!(style.track_line, None, "no line around Apple's track");
        assert_eq!(
            style.selected_weight,
            Some(600),
            "the chosen label is semibold"
        );
    }
    for dark in [false, true] {
        let colors = glass(dark, Density::Touch).colors;
        // The track is `tertiarySystemFill`, the thumb white (the mock-up's gray 3 in dark) and
        // the labels the label colour.
        assert_eq!(colors.segment_track, colors.fill, "dark {dark}");
        assert_eq!(
            colors.segment_thumb,
            if dark {
                rgb(99, 99, 102)
            } else {
                rgb(255, 255, 255)
            }
        );
        assert_eq!(colors.on_segment_track, colors.on_surface);
    }
    let shadow = glass(false, Density::Touch)
        .levels
        .lift
        .shadow
        .expect("a lift");
    assert_eq!(
        (shadow.dy, shadow.blur, shadow.color),
        (3.0, 4.0, c(0, 0, 0, 31))
    );
    let shadow = glass(false, Density::Compact)
        .levels
        .lift
        .shadow
        .expect("a lift");
    assert_eq!(
        (shadow.dy, shadow.blur, shadow.color),
        (1.0, 0.5, c(0, 0, 0, 20))
    );
}

fn fills(app: &TestApp) -> Vec<[f32; 4]> {
    testing::instances(app.scene())
        .quads
        .iter()
        .map(|q| q.fill)
        .collect()
}

#[test]
fn glass_surfaces_draw_glass() {
    for dark in [false, true] {
        let mut app = TestApp::new(|| {
            column((
                column((text("Bar"),)).material(MaterialRole::Bar),
                column((text("Sheet"),)).material(MaterialRole::Sheet),
            ))
        });
        app.app_mut().set_system_dark(dark);
        app.update(|| set_look(GLASS));
        app.settle();
        let theme = glass(dark, Density::Touch);
        let [bar, _, sheet] = glass_materials(&theme);
        let drawn = testing::instances(app.scene());
        let glass_fills: Vec<_> = drawn.glass.iter().map(|g| g.fallback).collect();
        let wanted = [bar.fallback, sheet.fallback].map(to_linear_premul);
        assert_eq!(glass_fills, wanted, "dark {dark}: two surfaces of glass");
        let fallback = to_linear_premul(bar.fallback);
        assert!(
            !fills(&app).contains(&fallback),
            "dark {dark}: no quad under them"
        );
    }
}

/// A 400 dp wide app at scale 1, in `density`, whose root installs the Glass look.
fn glass_app<V: framebind_core::View + 'static>(
    dark: bool,
    density: Density,
    root: impl FnOnce() -> V + 'static,
) -> TestApp {
    let config = TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        set_look(GLASS);
        root()
    });
    app.app_mut().set_system_dark(dark);
    app.app_mut().set_density(density);
    app.settle();
    // A full frame, so the scene holds every quad and not only what the last change moved.
    app.app_mut().repaint_all();
    app.settle();
    app
}

#[test]
fn glass_card_draws_the_group_radius_and_no_shadow() {
    for (dark, density, radius) in [
        (false, Density::Touch, 26.0),
        (true, Density::Touch, 26.0),
        (false, Density::Compact, 12.0),
        (true, Density::Compact, 12.0),
    ] {
        // Tall enough that no corner is clamped to half the card's height. The root's
        // background is the surface's clear colour, so a card in that colour would be dropped.
        let app = glass_app(dark, density, || {
            column((card((
                text("One"),
                text("Two"),
                text("Three"),
                text("Four"),
            )),))
            .background(ColorRole::Background)
        });
        let i = testing::instances(app.scene());
        let theme = glass(dark, density);
        let quad = i
            .quads
            .iter()
            .find(|q| q.radii == [radius; 4])
            .unwrap_or_else(|| panic!("{density:?} dark={dark}: a card of radius {radius}"));
        assert_eq!(quad.fill, to_linear_premul(theme.colors.surface));
        assert_eq!(quad.border_width, 0.0, "no line");
        assert!(i.shadows.is_empty(), "no shadow");
    }
}

#[test]
fn tonal_button_rests_on_fill_in_both_densities() {
    for (dark, density, border) in [
        (false, Density::Touch, 0.0),
        (true, Density::Touch, 0.0),
        (false, Density::Compact, 0.5),
        (true, Density::Compact, 0.5),
    ] {
        let theme = glass(dark, density);
        assert_eq!(theme.controls.tonal_fill, ColorRole::Fill);
        let app = glass_app(dark, density, || {
            column((button("Tonal").variant(ButtonVariant::Tonal),))
        });
        let i = testing::instances(app.scene());
        let quad = i
            .quads
            .iter()
            .find(|q| q.fill == to_linear_premul(theme.colors.fill))
            .unwrap_or_else(|| panic!("{density:?} dark={dark}: a quad on Fill"));
        assert_eq!(quad.border_width, border, "{density:?} dark={dark}");
        if border > 0.0 {
            assert_eq!(quad.border, to_linear_premul(theme.colors.outline));
        }
    }
}

#[test]
fn glass_dialog_is_sheet_glass_with_todays_shadow() {
    for dark in [false, true] {
        let mut app = glass_app(dark, Density::Touch, || {
            let open = signal(true);
            column((dialog(open, "Delete?", text("Body")),)).grow(1.0)
        });
        app.app_mut().set_reduce_motion(true);
        app.settle();
        let theme = glass(dark, Density::Touch);
        let sheet = glass_of(theme.materials.get(MaterialRole::Sheet));
        let i = testing::instances(app.scene());
        let quad = i
            .glass
            .iter()
            .find(|g| g.fallback == to_linear_premul(sheet.fallback))
            .expect("the dialog's card of the sheet's glass");
        // An alert's radius and shadow, measured on the Mac and used for the iPhone.
        assert_eq!(quad.radii, [26.0; 4], "dark {dark}");
        // One shadow, the level's, and the glass's outline: no second shadow of the model's.
        assert_eq!(i.shadows.len(), 2);
        let line = &i.shadows[1];
        assert_eq!(line.bounds[0], quad.bounds[0] - 0.5, "the outline");
        assert!(line.blur < 1.0, "a line, not a shadow: {}", line.blur);
        let shadow = &i.shadows[0];
        assert_eq!(shadow.color, to_linear_premul(Rgba(0, 0, 0, 51)));
        assert_eq!(
            (shadow.blur, shadow.bounds[1] - quad.bounds[1]),
            (16.5, 10.0)
        );
    }
}

/// The refresh indicator's circle is the sheet's glass, 40 dp round, at both densities, and its
/// spinner's dots read on it: 3:1 against the sheet's opaque stand-in.
#[test]
fn glass_refresh_circle_is_sheet_glass() {
    for (dark, density) in [
        (false, Density::Touch),
        (true, Density::Touch),
        (false, Density::Compact),
        (true, Density::Compact),
    ] {
        let app = glass_app(dark, density, || {
            virtual_list(|| 100, 72.0, |i| text(format!("Row {i}")))
                .refresh(refresh(|| {}).refreshing(|| true))
        });
        let theme = glass(dark, density);
        let sheet = glass_of(theme.materials.get(MaterialRole::Sheet));
        let i = testing::instances(app.scene());
        let circle = i
            .glass
            .iter()
            .find(|g| g.radii == [20.0; 4])
            .unwrap_or_else(|| panic!("{density:?} dark={dark}: the circle"));
        assert_eq!(circle.fallback, to_linear_premul(sheet.fallback));
        assert_eq!(&circle.bounds[1..], [40.0, 40.0, 40.0]);
        let primary = to_linear_premul(theme.colors.primary);
        assert!(i.quads.iter().any(|q| q.fill == primary), "the lead dot");
        for ink in [theme.colors.primary, theme.colors.on_surface_muted] {
            let ratio = contrast(ink, sheet.fallback);
            assert!(ratio >= 3.0, "{density:?} dark={dark}: {ratio}");
        }
    }
}

#[test]
fn glass_field_draws_apples_hairline_and_the_medium_radius() {
    for (dark, density, border) in [
        (false, Density::Touch, rgb(235, 235, 235)),
        (true, Density::Touch, rgb(42, 42, 43)),
        (false, Density::Compact, rgb(235, 235, 235)),
        (true, Density::Compact, rgb(42, 42, 43)),
    ] {
        let theme = glass(dark, density);
        assert_eq!(theme.colors.get(ColorRole::FieldBorder), border);
        let app = glass_app(dark, density, || {
            column((text_field(signal(EditBuffer::new("name"))),))
        });
        let i = testing::instances(app.scene());
        // Apple's field radius is about 7; the field reads `Radius::m`, which is 12 here.
        let quad = i
            .quads
            .iter()
            .find(|q| q.radii == [theme.radius.m; 4] && q.border_width > 0.0)
            .expect("the field's box");
        assert_eq!(quad.border, to_linear_premul(border));
        assert_eq!(quad.border_width, 1.0);
    }
}

#[test]
fn menu_alert_and_snackbar_levels_are_the_measured_ones() {
    // Measured on the Mac (macOS 27.3) and used for the iPhone until it is measured there.
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let levels = glass(dark, density).levels;
            let shadow = framebind_core::ShadowStyle::new(10.0, 16.5, Rgba(0, 0, 0, 51));
            for (name, level, radius) in [
                ("raised", levels.raised, 12.0),
                ("snackbar", levels.snackbar, 12.0),
                ("overlay", levels.overlay, 26.0),
            ] {
                assert_eq!(level.radius, radius, "{name}");
                assert_eq!(level.line, None, "{name}");
                assert_eq!(level.shadow, Some(shadow), "{name}");
            }
            assert_eq!(
                levels.card.radius,
                if density == Density::Touch {
                    26.0
                } else {
                    12.0
                }
            );
            assert_eq!(levels.card.line, None);
            assert_eq!(levels.card.shadow, None);
        }
    }
}

/// A button under Glass's look at `density`, with 20 dp around it: its drawn box in dp (x0, y0,
/// x1, y1) and the count of its taps after a tap `dy` dp above the box's top, middle.
fn button_tapped_above(density: Density, dy: f32) -> ([f32; 4], u32) {
    let taps = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = std::rc::Rc::clone(&taps);
    let mut app = glass_app(false, density, move || {
        let tapped = std::rc::Rc::clone(&counted);
        column((button("Go").on_tap(move || tapped.set(tapped.get() + 1)),)).padding(20.0)
    });
    let b = app.node(&Finder::label("Go")).bounds_dp;
    let x = ((b.x0 + b.x1) / 2.0) as f32;
    app.tap_at(x, b.y0 as f32 - dy);
    (
        [b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32],
        taps.get(),
    )
}

#[test]
fn glass_buttons_draw_at_their_height_and_are_tapped_over_the_target() {
    // Touch: a 34.5 dp button in a 44 dp target, 4.75 dp over and under.
    let (b, taps) = button_tapped_above(Density::Touch, 4.0);
    assert_eq!(b[3] - b[1], 34.5, "the drawn height");
    assert_eq!(taps, 1, "4 dp above it, in the outset");
    assert_eq!(
        button_tapped_above(Density::Touch, 5.5).1,
        0,
        "past the target"
    );
    // Compact: 24 dp in a 24 dp target: no outset.
    let (b, taps) = button_tapped_above(Density::Compact, 0.5);
    assert_eq!(b[3] - b[1], 24.0, "the drawn height");
    assert_eq!(taps, 0, "half a dp above it misses");
}

// ---- the switch, the grouped list, the tab bar, the chip, the top bar and the search field ----

/// The new roles at one density and theme: Apple's system colours measured on macOS 27.3 (blue,
/// green, orange, purple, indigo, `tertiaryLabel` on the Mac), the HIG's and UIKit's published
/// values for the iPhone's `tertiaryLabel`, and the design's for the rest.
fn new_roles(density: Density, dark: bool) -> [(ColorRole, Rgba); 19] {
    let (blue, green, orange, purple, indigo) = if dark {
        (
            rgb(0, 145, 255),
            rgb(48, 209, 88),
            rgb(255, 146, 48),
            rgb(219, 52, 242),
            rgb(109, 124, 255),
        )
    } else {
        (
            rgb(0, 136, 255),
            rgb(52, 199, 89),
            rgb(255, 141, 40),
            rgb(203, 48, 224),
            rgb(97, 85, 245),
        )
    };
    // `tertiaryLabel`: 60, 60, 67 at 0.30 and 235, 235, 245 at 0.30 on the iPhone (UIKit's
    // published values, to verify on a device); measured on the Mac.
    let faint = match (density, dark) {
        (Density::Compact, false) => c(0, 0, 0, 66),
        (Density::Compact, true) => c(255, 255, 255, 63),
        (_, false) => c(60, 60, 67, 77),
        (_, true) => c(235, 235, 245, 77),
    };
    // The secondary label (the icon colour) and the pressed fill are the palette's own.
    let apple = apple_colors(dark, density, None);
    // `systemFill`: 120, 120, 128 at 0.20 in light and 0.36 in dark on the iPhone;
    // the Mac's mini switch is the accent on black or white at alpha 25 (measured).
    let (on, off) = match (density, dark) {
        (Density::Compact, false) => (blue, c(0, 0, 0, 25)),
        (Density::Compact, true) => (blue, c(255, 255, 255, 25)),
        (_, false) => (green, c(120, 120, 128, 51)),
        (_, true) => (green, c(120, 120, 128, 92)),
    };
    let field_border = if dark {
        rgb(42, 42, 43)
    } else {
        rgb(235, 235, 235)
    };
    [
        (ColorRole::ControlAccent, blue),
        (ColorRole::SwitchOn, on),
        (ColorRole::TileBlue, blue),
        (ColorRole::TileOrange, orange),
        (ColorRole::TilePurple, purple),
        (ColorRole::TileIndigo, indigo),
        (ColorRole::TileGreen, green),
        (ColorRole::OnTile, rgb(255, 255, 255)),
        (ColorRole::FieldBorderHover, field_border),
        (ColorRole::AccentTint, c(blue.0, blue.1, blue.2, 31)),
        (ColorRole::AccentTintStrong, c(blue.0, blue.1, blue.2, 51)),
        (ColorRole::OnSurfaceFaint, faint),
        (ColorRole::Icon, apple.on_surface_muted),
        (ColorRole::ChipOn, rgb(0, 113, 227)),
        (ColorRole::OnChipOn, rgb(255, 255, 255)),
        (ColorRole::FillPressed, apple.surface_pressed),
        (ColorRole::SwitchKnob, rgb(255, 255, 255)),
        (ColorRole::SwitchOff, off),
        (ColorRole::SwitchOffHover, off),
    ]
}

#[test]
fn glass_control_tokens_match_the_tables() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let colors = glass(dark, density).colors;
            for (role, want) in new_roles(density, dark) {
                assert_draws(&colors, role, want, &format!("{density:?} dark={dark}"));
            }
        }
    }
    // Glass's knob shadow, unlike Soft's, is the mock-up's `0 2px 6px` at 0.18.
    let knob = ShadowStyle::new(2.0, 3.0, c(0, 0, 0, 46));
    let touch = glass(false, Density::Touch).controls;
    // Switch: the measured 61 x 28 track (the iPad idiom); the 38 x 24 pill knob at
    // inset 2 is the mock-up's, to verify on a device; no widening on press (to verify).
    assert_eq!(
        touch.switch,
        SwitchStyle::new(61.0, 28.0, 38.0, 2.0, 0.0, knob)
    );
    // List: 52 is the mock-up's row (51.5 measured on the iPad idiom); 62 is two lines of 22 and
    // 20 with 10 either side (derived); 16, 30, 40, a 20 separator inset measured, a gap of 12,
    // 20 above a section: to verify against the twin.
    assert_eq!(
        touch.list,
        ListStyle::new(52.0, 62.0, 16.0, 30.0, 40.0, 20.0, 20.0)
            .with_leading_gap(12.0)
            .with_tile(8.0, None)
    );
    // Tab bar: 62 tall, equal shares, a 54 dp lozenge (inset 4, radius 27), 22 dp icons, 26 above
    // the bottom and 21 from the sides (8.7's estimates); the label sits in the lozenge at 10 dp,
    // weight 600; the lozenge is `Fill` (the opaque stand-in for the glass one).
    assert_eq!(
        touch.tab_bar,
        TabBarStyle::new(62.0, 0.0, 0.0, 54.0, 22.0, 26.0, 21.0)
            .with_pill_role(ColorRole::Fill)
            .with_label_in_pill()
            .with_label(10.0, 600)
    );
    // Chip: Soft's sizes on `Fill` until the twin says otherwise (to verify, 16c).
    assert_eq!(
        touch.chip,
        ChipStyle::new(32.0, 12.0, 8.0, 14.0).with_fill(ColorRole::Fill)
    );
    // Top bar: 44, a 52 dp large title line, 44 dp buttons, 16 dp inset (8.7's estimates).
    assert_eq!(touch.top_bar, TopBarStyle::new(44.0, 52.0, 44.0, 16.0));
    // Search: a capsule on `Fill` with no border (HIG, Search fields).
    assert_eq!(touch.search, SearchStyle::new(true, ColorRole::Fill, None));

    let compact = glass(false, Density::Compact).controls;
    // A grouped form's mini switch on macOS 27.3: a 36 x 16 track, a 21 x 13 knob at 1.5.
    assert_eq!(
        compact.switch,
        SwitchStyle::new(
            36.0,
            16.0,
            21.0,
            1.5,
            0.0,
            ShadowStyle::new(1.0, 0.5, c(0, 0, 0, 20))
        )
    );
    assert_eq!(compact.toggle_shape, ToggleShape::Track);
    assert_eq!(
        compact.list,
        ListStyle::new(34.0, 42.0, 12.0, 22.0, 22.0, 20.0, 16.0)
            .with_leading_gap(10.0)
            .with_tile(6.0, None)
    );
    // A narrow window shows the tab bar: `Touch`'s values.
    assert_eq!(compact.tab_bar, touch.tab_bar);
    assert_eq!(
        compact.chip,
        ChipStyle::new(24.0, 9.0, 6.0, 12.0).with_fill(ColorRole::Fill)
    );
    // Top bar: the measured toolbar, 35 dp items 8.5 dp from the edge (8.7); the 40 dp large
    // title line and the 16 dp inset are estimates.
    assert_eq!(compact.top_bar, TopBarStyle::new(52.0, 40.0, 35.0, 16.0));
    // The Mac's search field is a capsule (8.7, measured); its hairline is the field border.
    assert_eq!(
        compact.search,
        SearchStyle::new(true, ColorRole::Surface, Some(ColorRole::FieldBorder))
    );
}

#[test]
fn glass_display_and_number_follow_apples_styles() {
    let line = |style: framebind_widgets::TypeStyle| {
        (style.size, (style.size * style.line_height).round())
    };
    for dark in [false, true] {
        let touch = glass(dark, Density::Touch).type_scale;
        // Large Title 34 / 41 bold; Title 2 22 / 28 (to verify on a device).
        let display = touch.get(TypeRole::Display);
        assert_eq!((line(display), display.weight), ((34.0, 41.0), 700));
        let number = touch.get(TypeRole::Number);
        assert_eq!((line(number), number.weight), ((22.0, 28.0), 600));
        // macOS Large Title 26 / 32 and Title 1 22 / 26 (to verify against the twin).
        let compact = glass(dark, Density::Compact).type_scale;
        let display = compact.get(TypeRole::Display);
        assert_eq!((line(display), display.weight), ((26.0, 32.0), 700));
        let number = compact.get(TypeRole::Number);
        assert_eq!((line(number), number.weight), ((22.0, 26.0), 600));
    }
}

/// The pairs of the new roles that fall under their threshold, and the least ratio each may
/// have: Apple's own system colours, accepted as those of `EXCEPTIONS` are. A symbol or a
/// control edge needs 3:1, text 4.5:1. The ratios are the measured ones rounded down, after
/// alpha blending over the density's surface or page.
///
/// The white label on a tile is a symbol; the green and orange tiles are Apple's own and read
/// under 3:1 in both themes. The accent text on `AccentTint` is Apple's blue as text. The
/// green on track, the Mac's blue on track on its light page, the pale off track and the
/// field's hairline are Apple's own: the hairline and the off track draw an edge that Apple does
/// not hold to 3:1.
const NEW_EXCEPTIONS: &[(Density, bool, &str, f64)] = &[
    (Density::Touch, false, "accent/tint", 3.05),
    (Density::Compact, false, "accent/tint", 3.05),
    (Density::Compact, true, "accent/tint", 3.46),
    (Density::Compact, false, "control_accent/background", 2.97),
    (Density::Compact, false, "focus/background", 2.97),
    // The sidebar's pane in light: Apple's blue as a row's icon, which stands beside its label. The
    // focus ring of a row takes the darker blue of a filled button, 3.80:1.
    (Density::Touch, false, "sidebar_icon/pane", 2.84),
    (Density::Compact, false, "sidebar_icon/pane", 2.84),
    (Density::Touch, false, "focus/track on background", 2.75),
    (Density::Compact, false, "focus/track on background", 2.59),
    (Density::Touch, false, "switch_on/surface", 2.21),
    (Density::Touch, false, "switch_on/background", 1.98),
    (Density::Compact, false, "switch_on/background", 2.97),
    (Density::Touch, false, "switch_off/surface", 1.26),
    (Density::Touch, true, "switch_off/surface", 1.57),
    (Density::Compact, false, "switch_off/surface", 1.24),
    (Density::Compact, true, "switch_off/surface", 1.35),
    (Density::Touch, false, "knob/switch_off", 1.26),
    (Density::Compact, false, "knob/switch_off", 1.24),
    (Density::Touch, false, "field_border_hover/surface", 1.19),
    (Density::Touch, true, "field_border_hover/surface", 1.18),
    (Density::Compact, false, "field_border_hover/surface", 1.19),
    (Density::Compact, true, "field_border_hover/surface", 1.11),
    (Density::Touch, false, "on_tile/tile_orange", 2.30),
    (Density::Touch, false, "on_tile/tile_green", 2.21),
    (Density::Touch, true, "on_tile/tile_orange", 2.23),
    (Density::Touch, true, "on_tile/tile_green", 2.02),
    (Density::Compact, false, "on_tile/tile_orange", 2.30),
    (Density::Compact, false, "on_tile/tile_green", 2.21),
    (Density::Compact, true, "on_tile/tile_orange", 2.23),
    (Density::Compact, true, "on_tile/tile_green", 2.02),
];

/// Fails when `ratio` is under what the pair is allowed: its recorded ratio, or `min`. A pair
/// that is recorded and reaches `min` fails too: unlist it.
fn check_new(density: Density, dark: bool, name: &str, ratio: f64, min: f64) {
    let recorded = NEW_EXCEPTIONS
        .iter()
        .find(|(d, k, n, _)| *d == density && *k == dark && *n == name)
        .map(|(.., r)| *r);
    match recorded {
        Some(recorded) => {
            assert!(
                ratio < min,
                "{density:?} dark={dark} {name}: {ratio:.2} passes, unlist it"
            );
            assert!(
                ratio >= recorded,
                "{density:?} dark={dark} {name}: {ratio:.2} < recorded {recorded}"
            );
        }
        None => assert!(
            ratio >= min,
            "{density:?} dark={dark} {name}: {ratio:.2} < {min}"
        ),
    }
}

#[test]
fn new_text_pairs_meet_aa_contrast() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let t = glass(dark, density).colors;
            // White on the accent fill, 4.70:1.
            let ratio = contrast(t.on_chip_on, t.chip_on);
            check_new(density, dark, "on_chip_on/chip_on", ratio, 4.5);
            // Apple's blue as text on its own tint over the surface.
            let ratio = contrast(t.primary, over(t.accent_tint, t.surface));
            check_new(density, dark, "accent/tint", ratio, 4.5);
            let ratio = contrast(t.on_surface, over(t.accent_tint, t.surface));
            check_new(density, dark, "on/tint", ratio, 4.5);
            let ratio = contrast(t.on_surface, over(t.fill_pressed, t.surface));
            check_new(density, dark, "on/pressed", ratio, 4.5);
        }
    }
}

#[test]
fn control_edges_meet_three_to_one() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let t = glass(dark, density).colors;
            let pairs = [
                ("control_accent/surface", t.control_accent, t.surface),
                ("control_accent/background", t.control_accent, t.background),
                ("focus/surface", t.focus, t.surface),
                ("focus/background", t.focus, t.background),
                // A segment's ring lies on the track, whose fill is see-through.
                ("focus/track", t.focus, over(t.segment_track, t.surface)),
                (
                    "focus/track on background",
                    t.focus,
                    over(t.segment_track, t.background),
                ),
                // A row's icon beside its label, and the button that hides the sidebar.
                ("sidebar_icon/pane", t.sidebar_icon, t.chrome),
                ("icon/background", t.icon, t.background),
                ("icon/surface", t.icon, t.surface),
                ("switch_on/surface", t.switch_on, t.surface),
                ("switch_on/background", t.switch_on, t.background),
                ("switch_off/surface", t.switch_off, t.surface),
                (
                    "field_border_hover/surface",
                    t.field_border_hover,
                    t.surface,
                ),
            ];
            for (name, edge, base) in pairs {
                check_new(density, dark, name, contrast(edge, base), 3.0);
            }
            for glass in glass_materials(&glass(dark, density)) {
                let ratio = contrast(t.focus, glass.fallback);
                check_new(density, dark, "focus/fallback", ratio, 3.0);
            }
            let track = over(t.switch_off, t.surface);
            check_new(
                density,
                dark,
                "knob/switch_off",
                contrast(t.switch_knob, track),
                3.0,
            );
        }
    }
}

#[test]
fn tile_symbols_meet_their_recorded_ratios() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let t = glass(dark, density).colors;
            for (name, tile) in [
                ("on_tile/tile_blue", t.tile_blue),
                ("on_tile/tile_orange", t.tile_orange),
                ("on_tile/tile_purple", t.tile_purple),
                ("on_tile/tile_indigo", t.tile_indigo),
                ("on_tile/tile_green", t.tile_green),
            ] {
                check_new(density, dark, name, contrast(t.on_tile, tile), 3.0);
            }
        }
    }
}

/// The slider's sizes and its other fields: the thumb's height at rest and pressed, its width,
/// the track's height, the slider's height, the track's role past the thumb, the thumb's role and
/// its shadow.
type SliderValues = ([f32; 5], ColorRole, ColorRole, Option<ShadowStyle>);

fn slider_values(s: &SliderStyle) -> SliderValues {
    (
        [
            s.thumb_height,
            s.thumb_pressed_height,
            s.thumb_width,
            s.track_height,
            s.height,
        ],
        s.track_role,
        s.thumb_role,
        s.thumb_shadow,
    )
}

#[test]
fn glass_choice_tokens_match_the_tables() {
    for dark in [false, true] {
        let touch = glass(dark, Density::Touch).controls;
        // iOS draws no checkbox and no radio (HIG Toggles), so `Touch` draws the Mac forms at a
        // touch size: a 22 dp box of radius 6 and a 22 dp ring with an 8 dp centre (proposed, a
        // choice with no iOS original). The 1.5 dp line is Soft's at this size and the 3 dp mark
        // inset is the Mac's 2 in 16 scaled to 22 (both proposed). The empty box and ring take
        // `OnSurfaceMuted` (`secondaryLabel`), the one neutral role that reaches 3:1 for a
        // control's edge: the field's hairline would leave them unseen at a size Apple has no
        // original for.
        let muted = ColorRole::OnSurfaceMuted;
        // The check and the dot are the label on the accent, so that they read on any accent.
        let mark = ColorRole::OnPrimary;
        assert_eq!(
            touch.checkbox,
            CheckboxStyle::new(22.0, 6.0, 1.5, 3.0)
                .with_border_role(muted)
                .with_mark_role(mark)
        );
        assert_eq!(
            touch.radio,
            RadioStyle::new(22.0, 1.5, 8.0)
                .with_border_role(muted)
                .with_mark_role(mark)
        );
        // `UISlider` on the iPad idiom is 34 dp tall (measured). The 28 dp white thumb
        // with the switch knob's shadow, its 4 dp track and no growth while pressed are to verify
        // on a device; the track past the thumb is `systemFill`, which `SwitchOff` holds.
        assert_eq!(
            slider_values(&touch.slider),
            (
                [28.0, 28.0, 28.0, 4.0, 34.0],
                ColorRole::SwitchOff,
                ColorRole::SwitchKnob,
                Some(ShadowStyle::new(2.0, 3.0, c(0, 0, 0, 46)))
            )
        );

        let compact = glass(dark, Density::Compact).controls;
        // A 16 dp box (measured; `NSButton` checkbox 16 x 16 on macOS 27.3). Radius
        // 4, a 1 dp line and a 2 dp mark inset are to verify.
        assert_eq!(
            compact.checkbox,
            CheckboxStyle::new(16.0, 4.0, 1.0, 2.0)
                .with_border_role(muted)
                .with_mark_role(mark)
        );
        // Measured on macOS 27.3: an `NSButton` radio is 16 x 16 and its chosen dot 5 dp wide.
        // The 1 dp ring is the checkbox's line (to verify).
        assert_eq!(
            compact.radio,
            RadioStyle::new(16.0, 1.0, 5.0)
                .with_border_role(muted)
                .with_mark_role(mark)
        );
        // `UISlider` on the Mac idiom is 16 dp tall. Measured on macOS 27.3: the knob
        // is a 20 x 16 capsule and the bar rect 6 dp tall (`NSSliderCell` `knobRect` and
        // `barRect`). The drawn track's thickness, no growth while pressed and the bordered
        // button's lift as its shadow are to verify.
        assert_eq!(
            slider_values(&compact.slider),
            (
                [16.0, 16.0, 20.0, 6.0, 16.0],
                ColorRole::SwitchOff,
                ColorRole::SwitchKnob,
                Some(ShadowStyle::new(1.0, 0.5, c(0, 0, 0, 20)))
            )
        );
    }
}

/// The choice pairs under 3:1 and the least ratio each may have, after alpha blending; a pair
/// that reaches 3:1 fails too (unlist it). The empty checkbox's and radio's edge is
/// `OnSurfaceMuted` at both densities, so none is listed. Apple's blue on the Mac's light page
/// is the 2.97 that `control_edges_meet_three_to_one` records. The slider's white thumb on the
/// white surface is 1.00 in light: its shadow separates it, as Apple's knob does.
const CHOICE_EXCEPTIONS: &[(Density, bool, &str, f64)] = &[
    (Density::Touch, false, "thumb/surface", 1.00),
    (Density::Compact, false, "thumb/surface", 1.00),
    (Density::Compact, false, "accent/page", 2.97),
];

#[test]
fn choice_marks_meet_three_to_one() {
    let mut failures = Vec::new();
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let theme = glass(dark, density);
            let (t, k) = (theme.colors, theme.controls);
            assert_eq!(k.checkbox.border_role, k.radio.border_role, "one edge");
            let border = t.get(k.checkbox.border_role);
            let pairs = [
                ("border/surface", border, t.surface),
                ("border/page", border, t.background),
                ("thumb/surface", t.get(k.slider.thumb_role), t.surface),
                ("accent/surface", t.control_accent, t.surface),
                ("accent/page", t.control_accent, t.background),
                ("mark/accent", t.switch_knob, t.control_accent),
            ];
            for (name, a, b) in pairs {
                let ratio = contrast(a, b);
                let recorded = CHOICE_EXCEPTIONS
                    .iter()
                    .find(|(d, k, n, _)| *d == density && *k == dark && *n == name)
                    .map(|(.., r)| *r);
                let ok = match recorded {
                    Some(least) => ratio < 3.0 && ratio >= least,
                    None => ratio >= 3.0,
                };
                if !ok {
                    failures.push(format!("{density:?} dark={dark} {name}: {ratio:.2}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn the_accent_drives_the_glass_control_roles() {
    let accent = Accent::new(rgb(0, 120, 60), rgb(120, 240, 180));
    for dark in [false, true] {
        let plain = glass(dark, Density::Touch).colors;
        let themed = GLASS
            .with_accent(accent)
            .theme(input(dark, Density::Touch))
            .colors;
        let color = if dark { accent.dark } else { accent.light };
        assert_eq!(themed.control_accent, color, "dark {dark}");
        assert_eq!(themed.chip_on, color, "the chip's fill is the accent");
        for (role, alpha) in [
            (ColorRole::AccentTint, 31),
            (ColorRole::AccentTintStrong, 51),
        ] {
            assert_draws(&themed, role, with_alpha(color, alpha), "the tint");
        }
        // Apple's switch stays green and the tiles stay system colours whatever the tint.
        for role in [
            ColorRole::SwitchOn,
            ColorRole::TileBlue,
            ColorRole::TileGreen,
            ColorRole::SwitchOff,
        ] {
            assert_eq!(themed.get(role), plain.get(role), "{role:?}");
        }
    }
}

// ---- what existed before must not move ----

const OLD_ROLES: [ColorRole; 24] = [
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
];

/// The six styles `Controls` had before the checkbox, the radio and the slider.
type OldStyles = (
    SwitchStyle,
    ListStyle,
    TabBarStyle,
    ChipStyle,
    TopBarStyle,
    SearchStyle,
);

fn old_styles(k: &Controls) -> OldStyles {
    (k.switch, k.list, k.tab_bar, k.chip, k.top_bar, k.search)
}

/// Their values at HEAD before the choice tokens.
fn old_style_values(density: Density) -> OldStyles {
    let tab_bar = TabBarStyle::new(62.0, 0.0, 0.0, 54.0, 22.0, 26.0, 21.0)
        .with_pill_role(ColorRole::Fill)
        .with_label_in_pill()
        .with_label(10.0, 600);
    match density {
        Density::Compact => (
            // The Mac's mini switch.
            SwitchStyle::new(
                36.0,
                16.0,
                21.0,
                1.5,
                0.0,
                ShadowStyle::new(1.0, 0.5, c(0, 0, 0, 20)),
            ),
            ListStyle::new(34.0, 42.0, 12.0, 22.0, 22.0, 20.0, 16.0)
                .with_leading_gap(10.0)
                .with_tile(6.0, None),
            tab_bar,
            ChipStyle::new(24.0, 9.0, 6.0, 12.0).with_fill(ColorRole::Fill),
            TopBarStyle::new(52.0, 40.0, 35.0, 16.0),
            SearchStyle::new(true, ColorRole::Surface, Some(ColorRole::FieldBorder)),
        ),
        _ => (
            SwitchStyle::new(
                61.0,
                28.0,
                38.0,
                2.0,
                0.0,
                ShadowStyle::new(2.0, 3.0, c(0, 0, 0, 46)),
            ),
            ListStyle::new(52.0, 62.0, 16.0, 30.0, 40.0, 20.0, 20.0)
                .with_leading_gap(12.0)
                .with_tile(8.0, None),
            tab_bar,
            ChipStyle::new(32.0, 12.0, 8.0, 14.0).with_fill(ColorRole::Fill),
            TopBarStyle::new(44.0, 52.0, 44.0, 16.0),
            SearchStyle::new(true, ColorRole::Fill, None),
        ),
    }
}

#[test]
fn existing_tokens_do_not_move() {
    for (density, dark, table) in [
        (Density::Touch, false, &GLASS_TOUCH_LIGHT_OLD),
        (Density::Touch, true, &GLASS_TOUCH_DARK_OLD),
        (Density::Compact, false, &GLASS_COMPACT_LIGHT_OLD),
        (Density::Compact, true, &GLASS_COMPACT_DARK_OLD),
    ] {
        let colors = glass(dark, density).colors;
        for (role, want) in OLD_ROLES.into_iter().zip(table) {
            assert_draws(&colors, role, *want, &format!("{density:?} dark={dark}"));
        }
    }
    let controls = |density| {
        let k = glass(false, density).controls;
        (
            [
                k.min_target,
                k.control_height,
                k.row_height,
                k.border_width,
                k.separator_width,
                k.focus_ring_width,
                k.focus_ring_offset,
            ],
            k.focus_ring_gap,
            k.button_shape,
            k.toggle_shape,
            k.tonal_fill,
            k.segmented,
        )
    };
    assert_eq!(
        controls(Density::Touch),
        (
            [44.0, 34.5, 44.0, 0.0, 0.5, 3.0, 0.0],
            false,
            ButtonShape::Capsule,
            ToggleShape::Track,
            ColorRole::Fill,
            SegmentedStyle::new(32.0, 2.0, 0.0, 14.0).with_selected_weight(600)
        )
    );
    assert_eq!(
        controls(Density::Compact),
        (
            [24.0, 24.0, 28.0, 0.5, 0.5, 3.0, 0.0],
            false,
            ButtonShape::Rounded(6.0),
            // The Mac's mini switch.
            ToggleShape::Track,
            ColorRole::Fill,
            SegmentedStyle::new(24.0, 2.0, 0.0, 10.0).with_selected_weight(600)
        )
    );
    for density in [Density::Touch, Density::Compact] {
        let k = glass(false, density).controls;
        assert_eq!(
            old_styles(&k),
            old_style_values(density),
            "{density:?} styles"
        );
    }
    let old_types = |density| {
        let scale = glass(false, density).type_scale;
        [
            TypeRole::Title,
            TypeRole::Headline,
            TypeRole::Body,
            TypeRole::Label,
            TypeRole::Caption,
        ]
        .map(|role| {
            let s = scale.get(role);
            (s.size, (s.size * s.line_height).round(), s.weight)
        })
    };
    assert_eq!(
        old_types(Density::Touch),
        [
            (34.0, 41.0, 700),
            (17.0, 22.0, 600),
            (17.0, 22.0, 400),
            (17.0, 22.0, 400),
            (13.0, 18.0, 400)
        ]
    );
    assert_eq!(
        old_types(Density::Compact),
        [
            (17.0, 22.0, 700),
            (13.0, 16.0, 700),
            (13.0, 16.0, 400),
            (13.0, 16.0, 400),
            (11.0, 14.0, 400)
        ]
    );
}

// Glass's old roles at HEAD before the control tokens, from a dump of the look.
const GLASS_TOUCH_LIGHT_OLD: [Rgba; 24] = [
    Rgba(242, 242, 247, 255),
    Rgba(255, 255, 255, 255),
    Rgba(209, 209, 214, 255),
    Rgba(0, 0, 0, 255),
    Rgba(60, 60, 67, 153),
    Rgba(0, 136, 255, 255),
    Rgba(255, 255, 255, 255),
    Rgba(0, 113, 227, 179),
    Rgba(198, 198, 200, 255),
    Rgba(255, 56, 60, 255),
    Rgba(0, 0, 0, 51),
    Rgba(60, 60, 67, 74),
    Rgba(118, 118, 128, 31),
    Rgba(120, 120, 128, 41),
    Rgba(0, 136, 255, 255),
    Rgba(0, 113, 227, 255),
    Rgba(235, 235, 235, 255),
    Rgba(255, 56, 60, 255),
    Rgba(255, 56, 60, 217),
    Rgba(255, 56, 60, 179),
    Rgba(255, 255, 255, 255),
    Rgba(118, 118, 128, 31),
    Rgba(255, 255, 255, 255),
    Rgba(0, 0, 0, 255),
];

const GLASS_TOUCH_DARK_OLD: [Rgba; 24] = [
    Rgba(0, 0, 0, 255),
    Rgba(28, 28, 30, 255),
    Rgba(58, 58, 60, 255),
    Rgba(255, 255, 255, 255),
    Rgba(235, 235, 245, 153),
    Rgba(0, 145, 255, 255),
    Rgba(255, 255, 255, 255),
    Rgba(0, 113, 227, 179),
    Rgba(56, 56, 58, 255),
    Rgba(255, 66, 69, 255),
    Rgba(0, 0, 0, 122),
    Rgba(84, 84, 88, 166),
    Rgba(118, 118, 128, 61),
    Rgba(120, 120, 128, 82),
    Rgba(0, 145, 255, 255),
    Rgba(0, 113, 227, 255),
    Rgba(42, 42, 43, 255),
    Rgba(255, 66, 69, 255),
    Rgba(255, 66, 69, 217),
    Rgba(255, 66, 69, 179),
    Rgba(255, 255, 255, 255),
    Rgba(118, 118, 128, 61),
    Rgba(99, 99, 102, 255),
    Rgba(255, 255, 255, 255),
];

const GLASS_COMPACT_LIGHT_OLD: [Rgba; 24] = [
    Rgba(236, 236, 236, 255),
    Rgba(255, 255, 255, 255),
    Rgba(120, 120, 128, 51),
    Rgba(0, 0, 0, 216),
    Rgba(0, 0, 0, 127),
    Rgba(0, 136, 255, 255),
    Rgba(255, 255, 255, 255),
    Rgba(0, 113, 227, 179),
    Rgba(231, 231, 232, 255),
    Rgba(255, 56, 60, 255),
    Rgba(0, 0, 0, 51),
    Rgba(0, 0, 0, 26),
    Rgba(118, 118, 128, 31),
    Rgba(120, 120, 128, 41),
    Rgba(0, 136, 255, 255),
    Rgba(0, 113, 227, 255),
    Rgba(235, 235, 235, 255),
    Rgba(255, 56, 60, 255),
    Rgba(255, 56, 60, 217),
    Rgba(255, 56, 60, 179),
    Rgba(255, 255, 255, 255),
    Rgba(118, 118, 128, 31),
    Rgba(255, 255, 255, 255),
    Rgba(0, 0, 0, 216),
];

const GLASS_COMPACT_DARK_OLD: [Rgba; 24] = [
    Rgba(30, 30, 30, 255),
    Rgba(50, 50, 50, 255),
    Rgba(120, 120, 128, 92),
    Rgba(255, 255, 255, 216),
    Rgba(255, 255, 255, 140),
    Rgba(0, 145, 255, 255),
    Rgba(255, 255, 255, 255),
    Rgba(0, 113, 227, 179),
    Rgba(42, 42, 44, 255),
    Rgba(255, 66, 69, 255),
    Rgba(0, 0, 0, 122),
    Rgba(255, 255, 255, 31),
    Rgba(118, 118, 128, 61),
    Rgba(120, 120, 128, 82),
    Rgba(0, 145, 255, 255),
    Rgba(0, 113, 227, 255),
    Rgba(42, 42, 43, 255),
    Rgba(255, 66, 69, 255),
    Rgba(255, 66, 69, 217),
    Rgba(255, 66, 69, 179),
    Rgba(255, 255, 255, 255),
    Rgba(118, 118, 128, 61),
    Rgba(99, 99, 102, 255),
    Rgba(255, 255, 255, 216),
];

/// The gallery's List page with the Glass look at `density`, on a tall phone viewport.
fn glass_list(density: Density) -> TestApp {
    let (width_px, scale) = VIEWPORTS[0];
    let mut app = home(density, width_px, scale);
    app.tap(&Finder::label("List").and_role(Role::ListItem));
    app.settle();
    app
}

#[test]
fn glass_list_rows_take_the_two_line_height() {
    for (density, height) in [(Density::Touch, 62.0), (Density::Compact, 42.0)] {
        let mut app = glass_list(density);
        let row = app
            .node(&Finder::label("Row 1").and_role(Role::ListItem))
            .bounds_dp;
        assert!(
            (row.y1 - row.y0 - height).abs() < 0.01,
            "{density:?}: a row is {height} dp"
        );
        // A header takes a whole row's height.
        let header = app
            .node(&Finder::label("Today").and_role(Role::Heading))
            .bounds_dp;
        assert!(
            (header.y1 - header.y0 - height).abs() < 0.01,
            "{density:?}: a header is a row tall"
        );
    }
}

#[test]
fn glass_list_groups_take_the_group_radius() {
    let (_, scale) = VIEWPORTS[0];
    for (density, radius) in [(Density::Touch, 26.0), (Density::Compact, 12.0)] {
        let mut app = glass_list(density);
        let quads = testing::instances(app.scene()).quads;
        let with = |radii: [f32; 4]| -> Vec<[f32; 4]> {
            quads
                .iter()
                .filter(|q| q.radii == radii.map(|r| r * scale))
                .map(|q| q.bounds)
                .collect()
        };
        let (top, bottom) = (
            with([radius, radius, 0.0, 0.0]),
            with([0.0, 0.0, radius, radius]),
        );
        let row = |app: &mut TestApp, title: &str| {
            app.node(&Finder::label(title).and_role(Role::ListItem))
        };
        let first = row(&mut app, "Row 1");
        let last = row(&mut app, "Row 9");
        assert!(
            top.iter().any(|g| holds(*g, &first, scale)),
            "{density:?}: Today's first row opens a group of radius {radius}"
        );
        assert!(
            bottom.iter().any(|g| holds(*g, &last, scale)),
            "{density:?}: Today's last row closes it"
        );
    }
}

#[test]
fn compact_switch_is_the_mac_mini_switch() {
    for dark in [false, true] {
        let k = glass(dark, Density::Compact).controls;
        // A grouped form's toggle on macOS 27.3 is a mini `NSSwitch`: a 36 x 16 track, a 21 x 13
        // knob 1.5 dp inside it (measured). The knob's shadow is the Mac's lift.
        assert_eq!(k.toggle_shape, ToggleShape::Track, "dark {dark}");
        assert_eq!(
            k.switch,
            SwitchStyle::new(
                36.0,
                16.0,
                21.0,
                1.5,
                0.0,
                ShadowStyle::new(1.0, 0.5, c(0, 0, 0, 20))
            )
        );
        // The 16 dp track reaches the 24 dp target through its hit outset.
        assert!(k.min_target >= 24.0 && k.switch.track_height < k.min_target);
    }
}

#[test]
fn compact_choice_edges_meet_three_to_one_on_the_card() {
    for (dark, least) in [(false, 3.9_f64), (true, 5.0)] {
        let theme = glass(dark, Density::Compact);
        let (t, k) = (theme.colors, theme.controls);
        let muted = ColorRole::OnSurfaceMuted;
        assert_eq!(k.checkbox.border_role, muted, "dark {dark}");
        assert_eq!(k.radio.border_role, muted, "dark {dark}");
        // The card of a grouped form is `Surface`; the edge must read on it and on the page.
        for (name, base) in [("card", t.surface), ("page", t.background)] {
            let ratio = contrast(t.get(muted), base);
            assert!(ratio >= 3.0, "dark {dark} {name}: {ratio:.2}");
        }
        let ratio = contrast(t.get(muted), t.surface);
        assert!(ratio >= least, "dark {dark} card: {ratio:.2}");
    }
}

#[test]
fn compact_switch_tracks_take_the_mac_colours() {
    let accent = Accent::new(rgb(0, 120, 60), rgb(120, 240, 180));
    for dark in [false, true] {
        // macOS 27.3's mini switch: the accent when on, `systemFill` when off (black at alpha 25
        // in light, white at alpha 25 in dark; measured).
        let t = glass(dark, Density::Compact).colors;
        assert_eq!(t.switch_on, t.control_accent, "dark {dark}");
        let off = if dark {
            c(255, 255, 255, 25)
        } else {
            c(0, 0, 0, 25)
        };
        for role in [ColorRole::SwitchOff, ColorRole::SwitchOffHover] {
            assert_draws(&t, role, off, &format!("dark {dark}"));
        }
        // The on track follows an app's accent, as the Mac's does.
        let themed = GLASS
            .with_accent(accent)
            .theme(input(dark, Density::Compact))
            .colors;
        let color = if dark { accent.dark } else { accent.light };
        assert_eq!(themed.switch_on, color, "dark {dark}");
        // The iPhone keeps `systemGreen`.
        let touch = glass(dark, Density::Touch).colors;
        assert_ne!(touch.switch_on, touch.control_accent, "dark {dark}");
    }
}

#[test]
fn the_slider_runs_from_clear_to_tinted() {
    // The level's clear end is the model's slider at 0 and its tinted end the slider at 1, on every
    // surface: turned round, a level toward Tinted would show more of the page.
    let materials = [
        GlassMaterial::Regular,
        GlassMaterial::Clear,
        GlassMaterial::Blur,
    ];
    let roles = [
        MaterialRole::Bar,
        MaterialRole::Floating,
        MaterialRole::Sheet,
        MaterialRole::Snackbar,
    ];
    for (dark, material) in [false, true]
        .into_iter()
        .flat_map(|dark| materials.map(|material| (dark, material)))
    {
        let theme = GLASS.theme(input(dark, Density::Touch).with_glass_material(material));
        for role in roles {
            let Material::Glass(tokens) = theme.materials.get(role) else {
                panic!("{role:?} is glass in the Glass look");
            };
            for (level, slider) in [(GlassLevel::CLEAR, 0.0), (GlassLevel::TINTED, 1.0)] {
                let drawn = tokens.at(level);
                assert_eq!(
                    [drawn.small, drawn.large],
                    glass_model(dark, material, slider),
                    "{role:?} {material:?} dark {dark} slider {slider}"
                );
            }
        }
    }
}

/// The phone's dynamic accent (#8F4C36 for light, #FFB59E for dark), and two mid-greys on each
/// side of where white stops reaching 4.5:1 (#767676 4.54:1, #777777 4.48:1).
const HARD_ACCENTS: [Rgba; 4] = [
    rgb(0x8F, 0x4C, 0x36),
    rgb(0xFF, 0xB5, 0x9E),
    rgb(0x76, 0x76, 0x76),
    rgb(0x77, 0x77, 0x77),
];

#[test]
fn labels_on_a_system_accent_reach_aa() {
    let mut failures = Vec::new();
    for color in HARD_ACCENTS {
        let look = GLASS.with_accent(Accent::new(color, color));
        for dark in [false, true] {
            for density in [Density::Touch, Density::Compact] {
                let t = look.theme(input(dark, density)).colors;
                let pairs = [
                    ("on_primary/primary_fill", t.on_primary, t.primary_fill),
                    ("on_chip_on/chip_on", t.on_chip_on, t.chip_on),
                    (
                        "on_sidebar_selected/sidebar_selected",
                        t.on_sidebar_selected,
                        t.sidebar_selected,
                    ),
                    // The pressed fill as the renderer draws it on the card.
                    (
                        "on_primary/pressed",
                        t.on_primary,
                        over(t.primary_pressed, t.surface),
                    ),
                ];
                for (name, text, fill) in pairs {
                    let ratio = contrast(text, fill);
                    if ratio < 4.5 {
                        failures.push(format!(
                            "{color:?} dark {dark} {density:?} {name}: {ratio:.2}"
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
