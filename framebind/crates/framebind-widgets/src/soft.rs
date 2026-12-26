//! The Soft look, the default look: Tailwind's zinc for every neutral, one indigo accent, 1 dp
//! hairlines, 600 titles, radii tied to size, solid materials.
//! [`DEFAULT_LOOK`](crate::DEFAULT_LOOK) and [`SOFT`](crate::SOFT) make their themes with
//! [`soft_theme`].
//!
//! The widgets read its levels, radii, tonal fill, field border, danger roles and sheet material.
//! A part the design draws that no token carries is left out: the hover steps of the primary fill
//! and the accent on controls (a filled button goes half way to its pressed fill in their place, an
//! on switch does not change), a secondary button's lift shadow and its text-coloured label, and a
//! snackbar's own fill and label colours in the dark theme, each need a token for one widget. The
//! design's table 9.6.5 keeps their values.

use framebind_core::{Density, Rgba, ShadowStyle};

use crate::control_styles::{
    CheckboxStyle, ChipStyle, ListStyle, RadioStyle, ScrollBarStyle, SliderStyle, SwitchStyle,
    TOUCH_SEARCH, TOUCH_SWITCH, TOUCH_TAB_BAR, TopBarStyle,
};
use crate::controls::{ButtonShape, Controls, FOCUS_RING_DP, SegmentedStyle, TOUCH_CONTROLS};
use crate::level::{Level, Levels};
use crate::look::{Accent, LookInput};
use crate::material::{Material, Materials};
use crate::theme::{ColorRole, Colors, Radius, SPACE, Theme, TypeScale, TypeStyle, faded};

// Tailwind's zinc scale.
const ZINC_50: Rgba = Rgba(250, 250, 250, 255);
const ZINC_100: Rgba = Rgba(244, 244, 245, 255);
const ZINC_200: Rgba = Rgba(228, 228, 231, 255);
const ZINC_300: Rgba = Rgba(212, 212, 216, 255);
const ZINC_400: Rgba = Rgba(161, 161, 170, 255);
const ZINC_500: Rgba = Rgba(113, 113, 122, 255);
const ZINC_600: Rgba = Rgba(82, 82, 91, 255);
const ZINC_700: Rgba = Rgba(63, 63, 70, 255);
const ZINC_800: Rgba = Rgba(39, 39, 42, 255);
const ZINC_900: Rgba = Rgba(24, 24, 27, 255);
const ZINC_950: Rgba = Rgba(9, 9, 11, 255);

// Tailwind's indigo and red steps the look uses.
const INDIGO_400: Rgba = Rgba(129, 140, 248, 255);
const INDIGO_500: Rgba = Rgba(99, 102, 241, 255);
const INDIGO_600: Rgba = Rgba(79, 70, 229, 255);
const INDIGO_700: Rgba = Rgba(67, 56, 202, 255);
const INDIGO_800: Rgba = Rgba(55, 48, 163, 255);
const RED_100: Rgba = Rgba(254, 226, 226, 255);
const RED_200: Rgba = Rgba(254, 202, 202, 255);
const RED_400: Rgba = Rgba(248, 113, 113, 255);
const RED_600: Rgba = Rgba(220, 38, 38, 255);
const RED_700: Rgba = Rgba(185, 28, 28, 255);
const RED_800: Rgba = Rgba(153, 27, 27, 255);
const RED_900: Rgba = Rgba(127, 29, 29, 255);
const RED_950: Rgba = Rgba(69, 10, 10, 255);

const WHITE: Rgba = Rgba(255, 255, 255, 255);

/// The light theme. `primary` is the accent as text, `primary_fill` the button's fill; `fill`,
/// `hover` and `surface_pressed` are the quiet fill (zinc 100); `outline` is the secondary
/// button's hairline border (zinc 300), `separator` the line of cards and rows (zinc 200) and
/// `field_border` a text field's border (zinc 500, 3:1). The danger button is red 600, 700 and 800
/// with a white label (4.83:1), the same in both themes. The roles of the switch, list, chip and tab bar:
/// the accent on controls and the on track are indigo 600, the tiles are `Fill` with zinc 700
/// symbols, the accent tints are indigo 600 at 0.08 and 0.14, faint text is zinc 400, the chip
/// is zinc 900 with a zinc 50 label, a pressed fill is zinc 200 and the off track is zinc 500
/// (600 on hover). A notice's danger container is red 100 with red 900 text (8.20:1). The window
/// chrome is zinc 100 with zinc 600 text (7.03:1), and a sidebar's selected row is the surface.
const LIGHT: Colors = Colors {
    background: ZINC_50,
    surface: WHITE,
    surface_pressed: ZINC_100,
    on_surface: ZINC_900,
    on_surface_muted: ZINC_500,
    primary: INDIGO_600,
    on_primary: WHITE,
    primary_pressed: INDIGO_800,
    outline: ZINC_300,
    danger: RED_600,
    scrim: Rgba(9, 9, 11, 102),
    separator: ZINC_200,
    fill: ZINC_100,
    hover: ZINC_100,
    focus: INDIGO_500,
    primary_fill: INDIGO_600,
    field_border: ZINC_500,
    danger_fill: RED_600,
    danger_hover: RED_700,
    danger_pressed: RED_800,
    on_danger: WHITE,
    segment_track: ZINC_100,
    segment_thumb: WHITE,
    on_segment_track: ZINC_600,
    control_accent: INDIGO_600,
    switch_on: INDIGO_600,
    tile_blue: ZINC_100,
    tile_orange: ZINC_100,
    tile_purple: ZINC_100,
    tile_indigo: ZINC_100,
    tile_green: ZINC_100,
    on_tile: ZINC_700,
    field_border_hover: ZINC_600,
    accent_tint: Rgba(79, 70, 229, 20),
    accent_tint_strong: Rgba(79, 70, 229, 36),
    on_surface_faint: ZINC_400,
    icon: ZINC_700,
    chip_on: ZINC_900,
    on_chip_on: ZINC_50,
    fill_pressed: ZINC_200,
    switch_knob: WHITE,
    switch_off: ZINC_500,
    switch_off_hover: ZINC_600,
    danger_container: RED_100,
    on_danger_container: RED_900,
    chrome: ZINC_100,
    on_chrome: ZINC_600,
    on_chrome_muted: ZINC_600,
    sidebar_selected: WHITE,
    on_sidebar_selected: ZINC_900,
    sidebar_icon: ZINC_600,
};

/// The dark theme. Surfaces lift by lightness (950, 900, 800), the accent text and the ring move
/// to indigo 400, and the button keeps indigo 600 for its white label. The accent on controls
/// and the on track are indigo 500 (3.97:1 on the surface, where indigo 600 is 2.82:1), the
/// accent tints are indigo 400 at 0.12 and 0.20, faint text is zinc 500, the chip is zinc 50 with
/// a zinc 950 label, a pressed fill is zinc 700 and the off track is zinc 500 (400 on hover).
/// A notice's danger container is red 950 with red 200 text (11.16:1). The window chrome is the
/// page's zinc 950 with zinc 400 text (7.76:1), and a sidebar's selected row is `Fill`.
const DARK: Colors = Colors {
    background: ZINC_950,
    surface: ZINC_900,
    surface_pressed: ZINC_800,
    on_surface: ZINC_50,
    on_surface_muted: ZINC_400,
    primary: INDIGO_400,
    on_primary: WHITE,
    primary_pressed: INDIGO_700,
    outline: ZINC_700,
    danger: RED_400,
    scrim: Rgba(0, 0, 0, 153),
    separator: ZINC_800,
    fill: ZINC_800,
    hover: ZINC_800,
    focus: INDIGO_400,
    primary_fill: INDIGO_600,
    field_border: ZINC_500,
    danger_fill: RED_600,
    danger_hover: RED_700,
    danger_pressed: RED_800,
    on_danger: WHITE,
    segment_track: ZINC_950,
    segment_thumb: ZINC_800,
    on_segment_track: ZINC_400,
    control_accent: INDIGO_500,
    switch_on: INDIGO_500,
    tile_blue: ZINC_800,
    tile_orange: ZINC_800,
    tile_purple: ZINC_800,
    tile_indigo: ZINC_800,
    tile_green: ZINC_800,
    on_tile: ZINC_300,
    field_border_hover: ZINC_400,
    accent_tint: Rgba(129, 140, 248, 31),
    accent_tint_strong: Rgba(129, 140, 248, 51),
    on_surface_faint: ZINC_500,
    icon: ZINC_300,
    chip_on: ZINC_50,
    on_chip_on: ZINC_950,
    fill_pressed: ZINC_700,
    switch_knob: WHITE,
    switch_off: ZINC_500,
    switch_off_hover: ZINC_400,
    danger_container: RED_950,
    on_danger_container: RED_200,
    chrome: ZINC_950,
    on_chrome: ZINC_400,
    on_chrome_muted: ZINC_400,
    sidebar_selected: ZINC_800,
    on_sidebar_selected: ZINC_50,
    sidebar_icon: ZINC_400,
};

/// A role of the type scale: size and line height in dp, and weight.
const fn style(size: f32, line_dp: f32, weight: u16) -> TypeStyle {
    TypeStyle::new(size, line_dp / size).with_weight(weight)
}

/// A page's large title and a large figure, `Touch`: 28 / 34 and 32 / 36 at 600 (9.6.1).
const DISPLAY_TOUCH: TypeStyle = style(28.0, 34.0, 600);
const NUMBER_TOUCH: TypeStyle = style(32.0, 36.0, 600);
/// `Compact`: both 22 / 28 at 600.
const DISPLAY_COMPACT: TypeStyle = style(22.0, 28.0, 600);
const NUMBER_COMPACT: TypeStyle = style(22.0, 28.0, 600);

const TYPE_TOUCH: TypeScale = TypeScale::new(
    style(20.0, 26.0, 600),
    style(16.0, 22.0, 600),
    style(16.0, 24.0, 400),
    style(15.0, 20.0, 500),
    style(13.0, 18.0, 400),
)
.with_display(DISPLAY_TOUCH)
.with_number(NUMBER_TOUCH);

const TYPE_COMPACT: TypeScale = TypeScale::new(
    style(15.0, 20.0, 600),
    style(13.0, 18.0, 600),
    style(13.0, 20.0, 400),
    style(13.0, 18.0, 500),
    style(12.0, 16.0, 400),
)
.with_display(DISPLAY_COMPACT)
.with_number(NUMBER_COMPACT);

/// Menu items 8, button and field 12, card 16.
const RADIUS_TOUCH: Radius = Radius::new(8.0, 12.0, 16.0, 999.0);
/// Menu items 6, button and field 8, card 12.
const RADIUS_COMPACT: Radius = Radius::new(6.0, 8.0, 12.0, 999.0);

/// A 30 dp segmented track with a 24 dp thumb (the design's 9.6.9).
const SEGMENTED_COMPACT: SegmentedStyle =
    SegmentedStyle::new(30.0, 2.0, 2.0, 10.0).with_track_line(1.0, ColorRole::Separator);

/// A 32 x 18 switch with a 14 dp knob (9.6.9).
const SWITCH_COMPACT: SwitchStyle =
    SwitchStyle::new(32.0, 18.0, 14.0, 2.0, 4.0, TOUCH_SWITCH.knob_shadow);

/// Rows of 32 and 44 dp, 10 dp of padding and a 22 dp tile or avatar (9.6.2, 9.6.9).
const LIST_COMPACT: ListStyle = ListStyle::new(32.0, 44.0, 10.0, 22.0, 22.0, 10.0, 16.0)
    .with_leading_gap(10.0)
    .with_tile(6.0, Some((1.0, ColorRole::Separator)));

/// A 24 dp chip (9.6.9).
const CHIP_COMPACT: ChipStyle = ChipStyle::new(24.0, 9.0, 6.0, 12.0);

/// The panel header, 48 dp, with 28 dp icon buttons (9.6.9).
const TOP_BAR_COMPACT: TopBarStyle = TopBarStyle::new(48.0, 48.0, 28.0, 28.0);

/// A 16 dp box of radius 4 with the `Touch` border (9.6.3, 9.6.9) and its mark 2 dp inside it
/// (proposed).
const CHECKBOX_COMPACT: CheckboxStyle = CheckboxStyle::new(16.0, 4.0, 1.5, 2.0);

/// A 16 dp ring (9.6.9) with a 6 dp centre (proposed).
const RADIO_COMPACT: RadioStyle = RadioStyle::new(16.0, 1.5, 6.0);

/// A 4 dp track and a 14 dp thumb that is 16 while pressed (proposed: the design draws no slider).
const SLIDER_COMPACT: SliderStyle = SliderStyle::new(4.0, 14.0, 16.0);

/// A bar that stays (proposed: the design draws no scroll bar): an 8 dp `Outline` thumb 2 dp from
/// the edges, at least 24 dp long, with no track.
const SCROLL_BAR_COMPACT: ScrollBarStyle = ScrollBarStyle::new(8.0, 2.0, 24.0)
    .with_fades(false)
    .with_thumb_role(ColorRole::Outline);

/// `Hover` at `Compact` as a share of `SurfacePressed`. A button with no fill of its own presses to
/// `SurfacePressed`, so its hover is a step weaker. `Touch`, which no pointer hovers, keeps the two
/// equal.
const HOVER_SHARE: f32 = 0.6;

/// 24 dp targets, 32 dp controls and rows. A narrow `Compact` window shows the bottom bar, at
/// `Touch`'s sizes; the search field is `Touch`'s too.
const CONTROLS_COMPACT: Controls =
    Controls::new(24.0, 32.0, 32.0, 1.0, 1.0, FOCUS_RING_DP, FOCUS_RING_DP)
        .with_focus_ring_gap(true)
        .with_button_shape(ButtonShape::Rounded(8.0))
        .with_segmented(SEGMENTED_COMPACT)
        .with_switch(SWITCH_COMPACT)
        .with_list(LIST_COMPACT)
        .with_tab_bar(TOUCH_TAB_BAR)
        .with_chip(CHIP_COMPACT)
        .with_top_bar(TOP_BAR_COMPACT)
        .with_search(TOUCH_SEARCH)
        .with_checkbox(CHECKBOX_COMPACT)
        .with_radio(RADIO_COMPACT)
        .with_slider(SLIDER_COMPACT)
        .with_scroll_bar(SCROLL_BAR_COMPACT);

/// The shadow of a raised surface: zinc 950 at `light_alpha` in the light theme, black at
/// `dark_alpha` in the dark one.
const fn shadow_of(
    dy: f32,
    sigma: f32,
    dark: bool,
    light_alpha: u8,
    dark_alpha: u8,
) -> ShadowStyle {
    if dark {
        ShadowStyle::new(dy, sigma, Rgba(0, 0, 0, dark_alpha))
    } else {
        ShadowStyle::new(dy, sigma, Rgba(9, 9, 11, light_alpha))
    }
}

/// The shadow of a menu and a snackbar (E2, the design's 9.6.4): 6 dp down, sigma 10.
pub(crate) const fn menu_shadow(dark: bool) -> ShadowStyle {
    shadow_of(6.0, 10.0, dark, 26, 128)
}

/// The edges of the design's depth levels (9.6.4), and the control lift: a card has a 1 dp line and no shadow; a menu
/// and a snackbar (E2) and a dialog (E3) have a 1 dp line (zinc 200, and 700 in the dark theme)
/// and one shadow each, the snackbar without the line because its fill is the inverse colour.
/// The shadow's sigma is half the design's CSS blur.
pub(crate) const fn levels(dark: bool, compact: bool) -> Levels {
    let raised_line = if dark {
        ColorRole::Outline
    } else {
        ColorRole::Separator
    };
    let (card, menu, dialog) = if compact {
        (12.0, 10.0, 14.0)
    } else {
        (16.0, 12.0, 20.0)
    };
    let shadow = menu_shadow(dark);
    Levels::new(
        Level::new(card).with_line(1.0, ColorRole::Separator),
        Level::new(menu)
            .with_line(1.0, raised_line)
            .with_shadow(shadow),
        Level::new(menu).with_shadow(shadow),
        Level::new(dialog)
            .with_line(1.0, raised_line)
            .with_shadow(shadow_of(20.0, 24.0, dark, 51, 153)),
    )
    .with_lift(
        Level::new(0.0)
            .with_line(1.0, raised_line)
            .with_shadow(shadow_of(1.0, 1.0, dark, 15, 102)),
    )
}

/// Every material is solid. A menu, a sheet and a dialog are white in the light theme and zinc
/// 800 (`Fill`) in the dark one, one step above the card's zinc 900.
fn materials(dark: bool) -> Materials {
    let surface = Material::Solid(ColorRole::Surface);
    let sheet = if dark {
        Material::Solid(ColorRole::Fill)
    } else {
        surface
    };
    Materials::new(surface, surface, sheet, surface)
}

/// The secondary button rests on white in the light theme and on `Fill` in the dark one, with a
/// hairline border.
fn tonal_fill(dark: bool) -> ColorRole {
    if dark {
        ColorRole::Fill
    } else {
        ColorRole::Surface
    }
}

/// `colors` for a user who asked for stronger contrast: the separators at zinc 500, and secondary
/// text one step darker in light and lighter in dark. `Outline` keeps its value: it is also the
/// pressed tonal button's fill under a `Primary` label and the progress track under the bar, and
/// no zinc step serves those and a field border at once.
fn stronger(colors: Colors, dark: bool) -> Colors {
    let muted = if dark { ZINC_300 } else { ZINC_600 };
    colors
        .with_role(crate::ColorRole::Separator, ZINC_500)
        .with_role(crate::ColorRole::OnSurfaceMuted, muted)
}

/// `colors` with the app's accent as the accent text, the button fill, the focus ring, the accent
/// on controls, the on track and the accent tints. The label on the button is
/// [`on_accent`](crate::on_accent) of it, and the pressed fill moves away from that label
/// ([`pressed_accent`](crate::pressed_accent)). The marks on the accent take the label through
/// [`marks_on_accent`]; the knob on the off track keeps `SwitchKnob`.
fn accented(colors: Colors, accent: Accent, dark: bool) -> Colors {
    let color = if dark { accent.dark } else { accent.light };
    let label = crate::look::on_accent(color);
    // The tints are the accent at 0.08 and 0.14 in light, 0.12 and 0.20 in dark (9.6.5).
    let (tint, strong) = if dark { (0.12, 0.20) } else { (0.08, 0.14) };
    colors
        .with_role(crate::ColorRole::Primary, color)
        .with_role(crate::ColorRole::PrimaryFill, color)
        .with_role(crate::ColorRole::Focus, color)
        .with_role(crate::ColorRole::ControlAccent, color)
        .with_role(crate::ColorRole::SwitchOn, color)
        .with_role(crate::ColorRole::AccentTint, faded(color, tint))
        .with_role(crate::ColorRole::AccentTintStrong, faded(color, strong))
        .with_role(crate::ColorRole::OnPrimary, label)
        .with_role(
            crate::ColorRole::PrimaryPressed,
            crate::look::pressed_accent(color),
        )
}

/// `controls` with the marks drawn on the accent in `OnPrimary`, the accent's label: the knob on
/// the on track, the check and the dot. With an app's accent they follow the label, as Material
/// 3's selected switch handle takes the on-primary colour; the knob on the off track keeps
/// `SwitchKnob`, white, since that track is not the accent.
fn marks_on_accent(controls: Controls) -> Controls {
    let role = crate::ColorRole::OnPrimary;
    controls
        .with_switch(controls.switch.with_on_knob_role(role))
        .with_checkbox(controls.checkbox.with_mark_role(role))
        .with_radio(controls.radio.with_mark_role(role))
}

/// The Soft look's theme for `input`: the density picks the type scale, the radii, the controls and
/// the strength of `Hover`, the theme picks the colours, stronger contrast darkens the separators
/// and the secondary text, and the accent replaces the indigo roles. Every material is solid, so reduced
/// transparency and power saving change nothing.
pub(crate) fn soft_theme(input: LookInput) -> Theme {
    let compact = input.density == Density::Compact;
    let mut colors = if input.dark { DARK } else { LIGHT };
    if input.increase_contrast {
        colors = stronger(colors, input.dark);
    }
    if let Some(accent) = input.accent {
        colors = accented(colors, accent, input.dark);
    }
    if compact {
        colors.hover = faded(colors.surface_pressed, HOVER_SHARE);
    }
    let (type_scale, radius, controls) = if compact {
        (TYPE_COMPACT, RADIUS_COMPACT, CONTROLS_COMPACT)
    } else {
        (TYPE_TOUCH, RADIUS_TOUCH, TOUCH_CONTROLS)
    };
    let controls = match input.accent {
        Some(_) => marks_on_accent(controls),
        None => controls,
    };
    Theme::new(colors, type_scale, SPACE, radius)
        .with_controls(controls.with_tonal_fill(tonal_fill(input.dark)))
        .with_materials(materials(input.dark))
        .with_levels(levels(input.dark, compact))
}
