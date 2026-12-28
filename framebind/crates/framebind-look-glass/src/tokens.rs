//! The values of the Glass look.
//!
//! iPhone values come from the Human Interface Guidelines (HIG) and UIKit's defaults, Mac values
//! from measurements on macOS. "Estimate" marks a value that was not checked against the system.
//!
//! The colour tables hold Apple's colours, made for a blend in sRGB. [`colors`] converts the
//! see-through ones for the renderer.

use framebind_core::{Density, GlassMaterial, GlassModel, GlassStyle, Rgba, ShadowStyle};
use framebind_widgets::{
    Accent, ButtonShape, CheckboxStyle, ChipStyle, ColorRole, Colors, Controls, GlassTokens, Level,
    Levels, ListStyle, LookInput, Material, Materials, RadioStyle, Radius, SPACE, SearchStyle,
    SegmentedStyle, SidebarStyle, SliderStyle, SwitchStyle, TabBarStyle, Theme, ToggleShape,
    TopBarStyle, TypeScale, TypeStyle, default_theme,
};

use crate::blend::{laid_over, matched};
use crate::model;

/// The see-through roles, matched to Apple's result on a card, where they are used most.
pub(crate) const ON_CARD: [ColorRole; 21] = [
    ColorRole::SurfacePressed,
    ColorRole::OnSurface,
    ColorRole::OnSurfaceMuted,
    ColorRole::PrimaryFill,
    ColorRole::PrimaryPressed,
    ColorRole::Scrim,
    ColorRole::Separator,
    ColorRole::Fill,
    ColorRole::Hover,
    ColorRole::DangerFill,
    ColorRole::DangerHover,
    ColorRole::DangerPressed,
    ColorRole::SegmentTrack,
    ColorRole::OnSegmentTrack,
    ColorRole::AccentTint,
    ColorRole::AccentTintStrong,
    ColorRole::OnSurfaceFaint,
    ColorRole::Icon,
    ColorRole::FillPressed,
    ColorRole::SwitchOff,
    ColorRole::SwitchOffHover,
];

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Rgba {
    Rgba(r, g, b, a)
}

const fn rgb(r: u8, g: u8, b: u8) -> Rgba {
    Rgba(r, g, b, 255)
}

/// The colours of one theme that differ between the iPhone and the Mac.
struct Palette {
    background: Rgba,
    surface: Rgba,
    surface_pressed: Rgba,
    on_surface: Rgba,
    on_surface_muted: Rgba,
    outline: Rgba,
    separator: Rgba,
    /// `tertiaryLabel`.
    faint: Rgba,
}

/// The colours of one theme that both densities share.
struct Shared {
    /// `systemBlue`.
    primary: Rgba,
    /// `systemRed`.
    danger: Rgba,
    /// A notice's container and the text on it.
    danger_container: Rgba,
    on_danger_container: Rgba,
    scrim: Rgba,
    /// `tertiarySystemFill`.
    fill: Rgba,
    /// `secondarySystemFill`.
    hover: Rgba,
    /// `systemFill`: the track of an off switch.
    system_fill: Rgba,
    /// `systemGreen`: the track of an on switch.
    green: Rgba,
    /// `systemOrange`, `systemPurple` and `systemIndigo`, for icon tiles.
    orange: Rgba,
    purple: Rgba,
    indigo: Rgba,
}

const TOUCH_LIGHT: Palette = Palette {
    background: rgb(242, 242, 247),
    surface: rgb(255, 255, 255),
    surface_pressed: rgb(209, 209, 214),
    on_surface: rgb(0, 0, 0),
    on_surface_muted: rgba(60, 60, 67, 153),
    outline: rgb(198, 198, 200),
    separator: rgba(60, 60, 67, 74),
    faint: rgba(60, 60, 67, 77),
};
const TOUCH_DARK: Palette = Palette {
    background: rgb(0, 0, 0),
    surface: rgb(28, 28, 30),
    surface_pressed: rgb(58, 58, 60),
    on_surface: rgb(255, 255, 255),
    on_surface_muted: rgba(235, 235, 245, 153),
    outline: rgb(56, 56, 58),
    separator: rgba(84, 84, 88, 166),
    faint: rgba(235, 235, 245, 77),
};
const COMPACT_LIGHT: Palette = Palette {
    background: rgb(236, 236, 236),
    surface: rgb(255, 255, 255),
    surface_pressed: rgba(120, 120, 128, 51),
    on_surface: rgba(0, 0, 0, 216),
    on_surface_muted: rgba(0, 0, 0, 127),
    outline: rgb(231, 231, 232),
    separator: rgba(0, 0, 0, 26),
    faint: rgba(0, 0, 0, 66),
};
const COMPACT_DARK: Palette = Palette {
    background: rgb(30, 30, 30),
    surface: rgb(50, 50, 50),
    surface_pressed: rgba(120, 120, 128, 92),
    on_surface: rgba(255, 255, 255, 216),
    on_surface_muted: rgba(255, 255, 255, 140),
    outline: rgb(42, 42, 44),
    separator: rgba(255, 255, 255, 31),
    faint: rgba(255, 255, 255, 63),
};

// Apple has no danger container. In light it is `systemRed` at 0.12 over white, with text of the
// red at 0.65 of its value. In dark it is the red at 0.20 over `Surface`, with text mixed 0.4
// towards white.
const LIGHT_SHARED: Shared = Shared {
    primary: rgb(0, 136, 255),
    danger: rgb(255, 56, 60),
    danger_container: rgb(255, 231, 232),
    on_danger_container: rgb(166, 36, 39),
    scrim: rgba(0, 0, 0, 51),
    fill: rgba(118, 118, 128, 31),
    hover: rgba(120, 120, 128, 41),
    system_fill: rgba(120, 120, 128, 51),
    green: rgb(52, 199, 89),
    orange: rgb(255, 141, 40),
    purple: rgb(203, 48, 224),
    indigo: rgb(97, 85, 245),
};
const DARK_SHARED: Shared = Shared {
    primary: rgb(0, 145, 255),
    danger: rgb(255, 66, 69),
    danger_container: rgb(73, 36, 38),
    on_danger_container: rgb(255, 142, 143),
    scrim: rgba(0, 0, 0, 122),
    fill: rgba(118, 118, 128, 61),
    hover: rgba(120, 120, 128, 82),
    system_fill: rgba(120, 120, 128, 92),
    green: rgb(48, 209, 88),
    orange: rgb(255, 146, 48),
    purple: rgb(219, 52, 242),
    indigo: rgb(109, 124, 255),
};

/// Darker than Apple's blue, on which a white label has only 3.52:1. Here it has 4.70:1.
const PRIMARY_FILL: Rgba = rgb(0, 113, 227);
const ON_PRIMARY: Rgba = rgb(255, 255, 255);
/// The accent as a tint, at 0.12 and 0.20. Estimates.
const TINT_ALPHA: u8 = 31;
const TINT_STRONG_ALPHA: u8 = 51;
/// `systemRed` at 0.85, for a hovered danger button. Estimate.
const DANGER_HOVER_ALPHA: u8 = 217;
/// A pressed filled or danger button dims its fill to 0.7. Estimate.
const PRESSED_ALPHA: u8 = 179;

fn palette(dark: bool, density: Density) -> &'static Palette {
    match (density, dark) {
        (Density::Compact, false) => &COMPACT_LIGHT,
        (Density::Compact, true) => &COMPACT_DARK,
        (_, false) => &TOUCH_LIGHT,
        (_, true) => &TOUCH_DARK,
    }
}

pub(crate) const fn with_alpha(color: Rgba, alpha: u8) -> Rgba {
    Rgba(color.0, color.1, color.2, alpha)
}

/// White in light, `systemGray2` in dark. Estimate.
const fn segment_thumb(dark: bool) -> Rgba {
    if dark {
        rgb(99, 99, 102)
    } else {
        rgb(255, 255, 255)
    }
}

/// The look's colours for the renderer, with the app's accent if it has one. The sidebar's text is
/// opaque, as it is only ever drawn on the pane.
fn colors(input: LookInput) -> Colors {
    let (dark, density) = (input.dark, input.density);
    let card = palette(dark, density).surface;
    let active = apple_colors(dark, density, input.accent);
    let apple = if input.has_keyboard() {
        active
    } else {
        without_accents(active, dark)
    };
    let on_pane = |role| laid_over(apple.get(role), apple.chrome);
    ON_CARD
        .into_iter()
        .fold(apple, |colors, role| {
            colors.with_role(role, matched(apple.get(role), card))
        })
        .with_role(ColorRole::OnChrome, on_pane(ColorRole::OnChrome))
        .with_role(ColorRole::OnChromeMuted, on_pane(ColorRole::OnChromeMuted))
}

/// The colours as Apple defines them, for a blend in sRGB.
pub(crate) fn apple_colors(dark: bool, density: Density, accent: Option<Accent>) -> Colors {
    let (p, s) = (
        palette(dark, density),
        if dark { &DARK_SHARED } else { &LIGHT_SHARED },
    );
    let (primary, fill) = match accent {
        Some(accent) => {
            let color = if dark { accent.dark } else { accent.light };
            (color, color)
        }
        None => (s.primary, PRIMARY_FILL),
    };
    let label_on = |color| accent.map_or(ON_PRIMARY, |_| framebind_widgets::on_accent(color));
    // Dimming an app's accent could take its label below 4.5:1, so it moves away from the label
    // instead.
    let pressed = accent.map_or(with_alpha(fill, PRESSED_ALPHA), |_| {
        framebind_widgets::pressed_accent(fill)
    });
    let (switch_on, switch_off) = switch_tracks(dark, density, s, primary);
    default_theme(dark)
        .colors
        .with_role(ColorRole::Background, p.background)
        .with_role(ColorRole::Surface, p.surface)
        .with_role(ColorRole::SurfacePressed, p.surface_pressed)
        .with_role(ColorRole::OnSurface, p.on_surface)
        .with_role(ColorRole::OnSurfaceMuted, p.on_surface_muted)
        .with_role(ColorRole::Primary, primary)
        .with_role(ColorRole::OnPrimary, label_on(fill))
        .with_role(ColorRole::PrimaryPressed, pressed)
        .with_role(ColorRole::Outline, p.outline)
        .with_role(ColorRole::FieldBorder, field_border(dark))
        .with_role(ColorRole::Danger, s.danger)
        .with_role(ColorRole::Scrim, s.scrim)
        .with_role(ColorRole::Separator, p.separator)
        .with_role(ColorRole::Fill, s.fill)
        .with_role(ColorRole::Hover, s.hover)
        .with_role(ColorRole::Focus, primary)
        .with_role(ColorRole::PrimaryFill, fill)
        .with_role(ColorRole::DangerFill, s.danger)
        .with_role(
            ColorRole::DangerHover,
            with_alpha(s.danger, DANGER_HOVER_ALPHA),
        )
        .with_role(
            ColorRole::DangerPressed,
            with_alpha(s.danger, PRESSED_ALPHA),
        )
        .with_role(ColorRole::OnDanger, ON_PRIMARY)
        .with_role(ColorRole::SegmentTrack, s.fill)
        .with_role(ColorRole::SegmentThumb, segment_thumb(dark))
        .with_role(ColorRole::OnSegmentTrack, p.on_surface)
        .with_role(ColorRole::ControlAccent, primary)
        .with_role(ColorRole::SwitchOn, switch_on)
        .with_role(ColorRole::TileBlue, s.primary)
        .with_role(ColorRole::TileOrange, s.orange)
        .with_role(ColorRole::TilePurple, s.purple)
        .with_role(ColorRole::TileIndigo, s.indigo)
        .with_role(ColorRole::TileGreen, s.green)
        .with_role(ColorRole::OnTile, ON_PRIMARY)
        .with_role(ColorRole::FieldBorderHover, field_border(dark))
        .with_role(ColorRole::AccentTint, with_alpha(primary, TINT_ALPHA))
        .with_role(
            ColorRole::AccentTintStrong,
            with_alpha(primary, TINT_STRONG_ALPHA),
        )
        .with_role(ColorRole::OnSurfaceFaint, p.faint)
        .with_role(ColorRole::Icon, p.on_surface_muted)
        .with_role(ColorRole::ChipOn, fill)
        .with_role(ColorRole::OnChipOn, label_on(fill))
        .with_role(ColorRole::FillPressed, p.surface_pressed)
        .with_role(ColorRole::SwitchKnob, ON_PRIMARY)
        .with_role(ColorRole::SwitchOff, switch_off)
        .with_role(ColorRole::SwitchOffHover, switch_off)
        .with_role(ColorRole::DangerContainer, s.danger_container)
        .with_role(ColorRole::OnDangerContainer, s.on_danger_container)
        // Matches the window to a solid pane.
        .with_role(ColorRole::Chrome, fallback(Tier::Panel, dark))
        .with_role(ColorRole::OnChrome, p.on_surface)
        .with_role(ColorRole::OnChromeMuted, p.on_surface_muted)
        // Apple's own blue and white: 3.52:1 in light and 3.23:1 in dark.
        .with_role(ColorRole::SidebarSelected, primary)
        .with_role(ColorRole::OnSidebarSelected, label_on(primary))
        .with_role(ColorRole::SidebarIcon, primary)
}

/// The greys that replace the accents of one theme in a window without the keyboard, measured in
/// AppKit.
struct Unemphasized {
    /// `unemphasizedSelectedContentBackgroundColor`.
    selected: Rgba,
    /// The bezel of every button, also of a default and a destructive one.
    bezel: Rgba,
    /// Twice as strong as `bezel`. Estimate.
    pressed: Rgba,
    /// An on switch, a checked box and a slider's filled track. AppKit's greys are as low as 1.3:1,
    /// so these are the nearest ones that keep 3:1 on the card, on the page and under a white knob.
    control: Rgba,
    /// A sidebar's icon. The light one is darker than AppKit's 136, to keep 3:1 on the pane.
    icon: Rgba,
}

const LIGHT_UNEMPHASIZED: Unemphasized = Unemphasized {
    selected: rgb(220, 220, 220),
    bezel: rgba(0, 0, 0, 20),
    pressed: rgba(0, 0, 0, 40),
    control: rgb(136, 136, 136),
    icon: rgb(132, 132, 132),
};
const DARK_UNEMPHASIZED: Unemphasized = Unemphasized {
    selected: rgb(70, 70, 70),
    bezel: rgba(255, 255, 255, 20),
    pressed: rgba(255, 255, 255, 40),
    control: rgb(123, 123, 123),
    icon: rgb(145, 145, 145),
};

/// Takes the accent from the controls, as AppKit does in a window without the keyboard. `Primary`
/// and `Danger` stay, so links and error texts keep their colour.
fn without_accents(active: Colors, dark: bool) -> Colors {
    let grey = of(dark, &LIGHT_UNEMPHASIZED, &DARK_UNEMPHASIZED);
    let label = laid_over(active.on_surface, grey.selected);
    active
        .with_role(ColorRole::PrimaryFill, grey.bezel)
        .with_role(ColorRole::OnPrimary, label)
        .with_role(ColorRole::PrimaryPressed, grey.pressed)
        // Keys go to another window.
        .with_role(ColorRole::Focus, Rgba(0, 0, 0, 0))
        .with_role(ColorRole::DangerFill, grey.bezel)
        .with_role(ColorRole::DangerHover, grey.bezel)
        .with_role(ColorRole::DangerPressed, grey.pressed)
        .with_role(ColorRole::OnDanger, label)
        .with_role(ColorRole::ControlAccent, grey.control)
        .with_role(ColorRole::SwitchOn, grey.control)
        .with_role(ColorRole::AccentTint, grey.selected)
        .with_role(
            ColorRole::AccentTintStrong,
            framebind_widgets::pressed_accent(grey.selected),
        )
        .with_role(ColorRole::ChipOn, grey.selected)
        .with_role(ColorRole::OnChipOn, label)
        .with_role(ColorRole::SidebarSelected, grey.selected)
        .with_role(ColorRole::OnSidebarSelected, label)
        .with_role(ColorRole::SidebarIcon, grey.icon)
}

/// The on and off tracks of a switch: `systemGreen` and `systemFill` on the iPhone, the accent and
/// a paler grey on the Mac. A slider's track has the off colour too.
fn switch_tracks(dark: bool, density: Density, s: &Shared, accent: Rgba) -> (Rgba, Rgba) {
    match (density, dark) {
        (Density::Compact, false) => (accent, rgba(0, 0, 0, 25)),
        (Density::Compact, true) => (accent, rgba(255, 255, 255, 25)),
        _ => (s.green, s.system_fill),
    }
}

/// A style of `size` dp with lines of `line` dp.
const fn style(size: f32, line: f32, weight: u16) -> TypeStyle {
    TypeStyle::new(size, line / size).with_weight(weight)
}

const BOLD: u16 = 700;
const SEMIBOLD: u16 = 600;
const REGULAR: u16 = 400;

/// Apple's text styles (HIG, Typography).
fn type_scale(density: Density) -> TypeScale {
    match density {
        Density::Compact => TypeScale::new(
            style(17.0, 22.0, BOLD),
            style(13.0, 16.0, BOLD),
            style(13.0, 16.0, REGULAR),
            style(13.0, 16.0, REGULAR),
            style(11.0, 14.0, REGULAR),
        )
        // Large Title and Title 1.
        .with_display(style(26.0, 32.0, BOLD))
        .with_number(style(22.0, 26.0, SEMIBOLD)),
        _ => TypeScale::new(
            style(34.0, 41.0, BOLD),
            style(17.0, 22.0, SEMIBOLD),
            style(17.0, 22.0, REGULAR),
            style(17.0, 22.0, REGULAR),
            style(13.0, 18.0, REGULAR),
        )
        // Large Title and Title 2.
        .with_display(style(34.0, 41.0, BOLD))
        .with_number(style(22.0, 28.0, SEMIBOLD)),
    }
}

/// Estimates, except for the medium radius, which is the default look's.
fn radius(density: Density) -> Radius {
    match density {
        Density::Compact => Radius::new(6.0, 12.0, 12.0, 999.0),
        _ => Radius::new(8.0, 12.0, 26.0, 999.0),
    }
}

/// The hairline of `NSTextField`, used for the iPhone too.
fn field_border(dark: bool) -> Rgba {
    if dark {
        rgb(42, 42, 43)
    } else {
        rgb(235, 235, 235)
    }
}

/// A card has no line and no shadow. The other levels are measured on `NSMenu` and `NSAlert` and
/// used for the iPhone too. Apple has no snackbar, so it takes a menu's level.
fn levels(density: Density) -> Levels {
    let shadow = ShadowStyle::new(10.0, 16.5, Rgba(0, 0, 0, 51));
    let menu = Level::new(12.0).with_shadow(shadow);
    Levels::new(
        Level::new(radius(density).l),
        menu,
        menu,
        Level::new(26.0).with_shadow(shadow),
    )
    .with_lift(lift(density))
}

/// The shadow of a bordered button and of a slider's knob on the Mac. Estimate.
const COMPACT_LIFT: ShadowStyle = ShadowStyle::new(1.0, 0.5, Rgba(0, 0, 0, 20));

/// The lift of a segmented control's thumb: a shadow with no line. Estimate.
fn lift(density: Density) -> Level {
    let shadow = match density {
        Density::Compact => COMPACT_LIFT,
        _ => ShadowStyle::new(3.0, 4.0, Rgba(0, 0, 0, 31)),
    };
    Level::new(0.0).with_shadow(shadow)
}

/// The iPhone's switch. The track is measured; the knob and its shadow are estimates.
const SWITCH: SwitchStyle = SwitchStyle::new(
    61.0,
    28.0,
    38.0,
    2.0,
    0.0,
    ShadowStyle::new(2.0, 3.0, Rgba(0, 0, 0, 46)),
);

/// The Mac's mini switch, which SwiftUI shows for a `Toggle` in a grouped form. The knob's shadow
/// is an estimate.
const MINI_SWITCH: SwitchStyle = SwitchStyle::new(36.0, 16.0, 21.0, 1.5, 0.0, COMPACT_LIFT);

/// iOS has no checkbox and no radio, so these are the Mac's forms at a touch size. The empty edge
/// is `OnSurfaceMuted`, because a field's hairline has only 1.19:1. The mark is `OnPrimary`, so it
/// reads on a light accent too.
const CHECKBOX_STYLE_TOUCH: CheckboxStyle = CheckboxStyle::new(22.0, 6.0, 1.5, 3.0)
    .with_border_role(ColorRole::OnSurfaceMuted)
    .with_mark_role(ColorRole::OnPrimary);
const RADIO_TOUCH: RadioStyle = RadioStyle::new(22.0, 1.5, 8.0)
    .with_border_role(ColorRole::OnSurfaceMuted)
    .with_mark_role(ColorRole::OnPrimary);

/// The Mac's 16 dp checkbox. The radius, the line and the mark's inset are estimates.
const CHECKBOX_STYLE_COMPACT: CheckboxStyle = CheckboxStyle::new(16.0, 4.0, 1.0, 2.0)
    .with_border_role(ColorRole::OnSurfaceMuted)
    .with_mark_role(ColorRole::OnPrimary);

/// The Mac's 16 dp radio with a 5 dp dot. The line is an estimate.
const RADIO_COMPACT: RadioStyle = RadioStyle::new(16.0, 1.0, 5.0)
    .with_border_role(ColorRole::OnSurfaceMuted)
    .with_mark_role(ColorRole::OnPrimary);

/// As tall as `UISlider`. The thumb and the track are estimates.
const SLIDER_TOUCH: SliderStyle = SliderStyle::new(4.0, 28.0, 28.0)
    .with_height(34.0)
    .with_track_role(ColorRole::SwitchOff)
    .with_thumb(ColorRole::SwitchKnob, Some(SWITCH.knob_shadow));

/// The Mac's slider: a 20 x 16 dp capsule knob on a 6 dp track.
const SLIDER_COMPACT: SliderStyle = SliderStyle::new(6.0, 16.0, 16.0)
    .with_thumb_width(20.0)
    .with_height(16.0)
    .with_track_role(ColorRole::SwitchOff)
    .with_thumb(ColorRole::SwitchKnob, Some(COMPACT_LIFT));

/// The tab bar, also shown by a narrow `Compact` window. Estimates.
const TAB_BAR: TabBarStyle = TabBarStyle::new(62.0, 0.0, 0.0, 54.0, 22.0, 26.0, 21.0)
    .with_pill_role(ColorRole::Fill)
    .with_label_in_pill()
    .with_label(10.0, SEMIBOLD);

/// The sidebar, shown by a wide `Compact` window only. The rows are measured on the Mac. The pane's
/// width and inset are estimates, and its radius of 8 is concentric with the window's 16.
const SIDEBAR: SidebarStyle =
    SidebarStyle::new(236.0, 28.0, 8.0, 10.0, 8.0, 0.0, 0.0).with_pane_radius(8.0);
/// In light, Apple's accent has only 2.84:1 on the pane, too little for a focus ring. The button's
/// darker blue has 3.80:1.
const SIDEBAR_LIGHT: SidebarStyle = SIDEBAR.with_focus_role(ColorRole::PrimaryFill);

/// The smallest target is 44 dp on the iPhone and 24 dp on the Mac (HIG, Accessibility). The
/// iPhone's button is 34.5 dp tall and is tapped over the whole target.
fn controls(dark: bool, density: Density) -> Controls {
    let sidebar = if dark { SIDEBAR } else { SIDEBAR_LIGHT };
    match density {
        Density::Compact => Controls::new(24.0, 24.0, 28.0, 0.5, 0.5, 3.0, 0.0)
            .with_button_shape(ButtonShape::Rounded(6.0))
            .with_toggle_shape(ToggleShape::Track)
            .with_tonal_fill(ColorRole::Fill)
            .with_segmented(
                SegmentedStyle::new(24.0, 2.0, 0.0, 10.0).with_selected_weight(SEMIBOLD),
            )
            .with_switch(MINI_SWITCH)
            .with_list(
                ListStyle::new(34.0, 42.0, 12.0, 22.0, 22.0, 20.0, 16.0)
                    .with_leading_gap(10.0)
                    .with_tile(6.0, None),
            )
            .with_tab_bar(TAB_BAR)
            .with_chip(ChipStyle::new(24.0, 9.0, 6.0, 12.0).with_fill(ColorRole::Fill))
            .with_top_bar(TopBarStyle::new(52.0, 40.0, 35.0, 16.0))
            .with_search(SearchStyle::new(
                true,
                ColorRole::Surface,
                Some(ColorRole::FieldBorder),
            ))
            .with_checkbox(CHECKBOX_STYLE_COMPACT)
            .with_radio(RADIO_COMPACT)
            .with_slider(SLIDER_COMPACT)
            .with_sidebar(sidebar),
        _ => Controls::new(44.0, 34.5, 44.0, 0.0, 0.5, 3.0, 0.0)
            .with_button_shape(ButtonShape::Capsule)
            .with_toggle_shape(ToggleShape::Track)
            .with_tonal_fill(ColorRole::Fill)
            .with_segmented(
                SegmentedStyle::new(32.0, 2.0, 0.0, 14.0).with_selected_weight(SEMIBOLD),
            )
            .with_switch(SWITCH)
            .with_list(
                ListStyle::new(52.0, 62.0, 16.0, 30.0, 40.0, 20.0, 20.0)
                    .with_leading_gap(12.0)
                    .with_tile(8.0, None),
            )
            .with_tab_bar(TAB_BAR)
            .with_chip(ChipStyle::new(32.0, 12.0, 8.0, 14.0).with_fill(ColorRole::Fill))
            .with_top_bar(TopBarStyle::new(44.0, 52.0, 44.0, 16.0))
            .with_search(SearchStyle::new(true, ColorRole::Fill, None))
            .with_checkbox(CHECKBOX_STYLE_TOUCH)
            .with_radio(RADIO_TOUCH)
            .with_slider(SLIDER_TOUCH)
            .with_sidebar(sidebar),
    }
}

/// The kind of glass surface. A larger one reads thicker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tier {
    /// A bar or a floating control.
    Bar,
    /// A bar's glass with the shadow of the snackbar's level.
    Snackbar,
    /// The sidebar.
    Panel,
    /// A sheet, a dialog or a menu.
    Sheet,
}

const fn of<T: Copy>(dark: bool, light: T, dark_value: T) -> T {
    if dark { dark_value } else { light }
}

/// The solid fill drawn instead of glass.
const fn fallback(tier: Tier, dark: bool) -> Rgba {
    match tier {
        Tier::Panel => of(dark, rgb(231, 231, 232), rgb(37, 38, 40)),
        Tier::Bar | Tier::Snackbar | Tier::Sheet => of(dark, rgb(246, 246, 248), rgb(38, 38, 40)),
    }
}

/// The sidebar's border, inside its edge.
const EDGE_DP: f32 = 0.5;
const fn edge(dark: bool) -> Rgba {
    of(dark, rgba(0, 0, 0, 18), rgba(0, 0, 0, 71))
}
/// The border with Increase Contrast.
const CONTRAST_EDGE_DP: f32 = 1.0;
const fn contrast_edge(dark: bool) -> Rgba {
    of(dark, rgba(0, 0, 0, 115), rgba(255, 255, 255, 115))
}

/// The tint that says how much the glass lets through. It is not drawn.
const fn tint(material: GlassMaterial, tier: Tier, dark: bool) -> Rgba {
    match (material, tier) {
        (GlassMaterial::Clear, _) => of(dark, rgba(255, 255, 255, 77), rgba(53, 52, 50, 200)),
        (_, Tier::Bar | Tier::Snackbar) => of(dark, rgba(255, 255, 255, 61), rgba(40, 40, 44, 41)),
        (_, Tier::Panel) => of(dark, rgba(226, 226, 229, 128), rgba(46, 47, 50, 115)),
        (_, Tier::Sheet) => of(dark, rgba(255, 255, 255, 148), rgba(30, 30, 32, 143)),
    }
}

/// The shadow of a bar or a floating control. The alpha is for a blend in linear light, where 0.28
/// looks like Apple's 0.13 in sRGB.
const SHADOW_DY_DP: f32 = 6.0;
const SHADOW_SIGMA_DP: f32 = 16.0;
const fn shadow_alpha(dark: bool) -> f32 {
    of(dark, 0.28, 0.41)
}

/// Adds the model's shadow to a bar's glass. A sheet and a snackbar have the shadow of their level,
/// and the sidebar has none.
fn with_bar_shadow(style: GlassStyle, tier: Tier, dark: bool) -> GlassStyle {
    if tier == Tier::Bar {
        style.with_shadow(SHADOW_DY_DP, SHADOW_SIGMA_DP, shadow_alpha(dark))
    } else {
        style
    }
}

/// Adds the dark line that Apple draws just outside its glass. Where the rim is bright, in dark and
/// on Clear, the line ends short of the top and the bottom. The sidebar has a border instead, or no
/// edge on Clear.
fn with_edge(style: GlassStyle, material: GlassMaterial, tier: Tier, dark: bool) -> GlassStyle {
    let clear = matches!(material, GlassMaterial::Clear);
    match (tier, clear, dark) {
        (Tier::Panel, true, _) => style,
        (Tier::Panel, false, _) => style.with_border(EDGE_DP, edge(dark)),
        (_, true, _) => style.with_outline(0.5, -0.25, 0.5),
        (_, false, false) => style.with_outline(0.5, 0.25, 0.5),
        (_, false, true) => style.with_outline(0.5, -0.25, 0.9),
    }
}

/// The glass of `material` at the five anchors of the level.
fn glass_tokens(material: GlassMaterial, tier: Tier, dark: bool) -> GlassTokens {
    let clear = matches!(material, GlassMaterial::Clear);
    let base = GlassStyle::new(tint(material, tier, dark), fallback(tier, dark));
    let base = with_edge(base, material, tier, dark);
    let base = if clear {
        base
    } else {
        with_bar_shadow(base, tier, dark)
    };
    GlassTokens::from_anchors(
        model::anchors(dark, material).map(|[small, large]| base.with_model(small, large)),
    )
}

/// The edge in an inactive window. The dark theme has no bright rim here, so its line goes all
/// round Regular and is stronger on Clear.
fn with_inactive_edge(
    style: GlassStyle,
    material: GlassMaterial,
    tier: Tier,
    dark: bool,
) -> GlassStyle {
    let clear = matches!(material, GlassMaterial::Clear);
    match (tier, clear, dark) {
        (Tier::Panel, ..) | (_, _, false) => with_edge(style, material, tier, dark),
        (_, true, true) => style.with_outline(0.5, -0.25, 0.78),
        (_, false, true) => style.with_outline(0.5, 0.4, 0.9),
    }
}

/// The glass in an inactive window.
fn inactive_glass(material: GlassMaterial, tier: Tier, dark: bool) -> GlassTokens {
    let base = GlassStyle::new(tint(material, tier, dark), fallback(tier, dark));
    let base = with_inactive_edge(base, material, tier, dark);
    GlassTokens::from_anchors(
        model::inactive_anchors(dark, material).map(|[small, large]| base.with_model(small, large)),
    )
}

/// Regular's widest blur.
const FROSTED_BLUR_DP: f32 = 34.0;

/// The glass with Reduce Transparency: Regular's most tinted anchor under a wide blur, for every
/// level and material.
fn frosted(tier: Tier, dark: bool) -> GlassTokens {
    let frost = |m: GlassModel| {
        let mut m = m.with_blur_dp(FROSTED_BLUR_DP);
        m.mix = [0.0; 2];
        m
    };
    let [small, large] = model::anchors(dark, GlassMaterial::Regular)[4];
    let style = GlassStyle::new(
        tint(GlassMaterial::Regular, tier, dark),
        fallback(tier, dark),
    )
    .with_model(frost(small), frost(large));
    let style = with_edge(style, GlassMaterial::Regular, tier, dark);
    GlassTokens::new(with_bar_shadow(style, tier, dark))
}

/// The fallback fill in place of glass.
fn opaque(tier: Tier, input: LookInput) -> GlassTokens {
    let fill = fallback(tier, input.dark);
    let style = GlassStyle::new(fill, fill);
    GlassTokens::new(if input.increase_contrast {
        style.with_border(CONTRAST_EDGE_DP, contrast_edge(input.dark))
    } else {
        style
    })
}

/// The system's settings win over the window's state, and both win over the app's material.
fn glass_surface(tier: Tier, input: LookInput) -> Material {
    let is_opaque = input.increase_contrast || input.power_saving || !input.backdrop_blur_available;
    Material::Glass(if is_opaque {
        opaque(tier, input)
    } else if input.reduce_transparency {
        frosted(tier, input.dark)
    } else if !input.window_active {
        inactive_glass(input.glass_material, tier, input.dark)
    } else {
        glass_tokens(input.glass_material, tier, input.dark)
    })
}

/// A card is content, so it is solid (HIG, Materials).
fn materials(input: LookInput) -> Materials {
    Materials::new(
        glass_surface(Tier::Bar, input),
        glass_surface(Tier::Bar, input),
        glass_surface(Tier::Sheet, input),
        Material::Solid(ColorRole::Surface),
    )
    .with_sidebar(glass_surface(Tier::Panel, input))
    .with_snackbar(glass_surface(Tier::Snackbar, input))
}

pub(crate) fn glass_theme(input: LookInput) -> Theme {
    let radius = radius(input.density);
    let controls = controls(input.dark, input.density);
    let controls = if input.has_keyboard() {
        controls
    } else {
        controls
            .with_tinted_ink(ColorRole::OnSurface)
            .with_accent_fill(ColorRole::ControlAccent)
    };
    Theme::new(colors(input), type_scale(input.density), SPACE, radius)
        .with_controls(controls)
        .with_materials(materials(input))
        .with_levels(levels(input.density))
}
