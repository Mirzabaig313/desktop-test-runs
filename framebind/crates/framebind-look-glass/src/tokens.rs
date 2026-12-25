//! The Glass look's tokens. A value's source is named where it is not obvious: "Mac table" is a
//! value measured on a Mac Catalyst window (Mac idiom), "HIG" is Apple's Human Interface
//! Guidelines, "UIKit" is a long-published UIKit default, and "to verify" is a value a device has
//! not confirmed. Alpha is a byte: a fraction times 255, rounded.
//!
//! The colours are Apple's own, for a blend in sRGB. [`colors`] gives the renderer, which blends in
//! linear light, the colours that draw the same (see [`crate::blend`]). The glass tokens are the
//! glass pass's and stay as they are.

use framebind_core::{Density, GlassMaterial, GlassStop, GlassStyle, Rgba, ShadowStyle};
use framebind_widgets::{
    Accent, ButtonShape, CheckboxStyle, ChipStyle, ColorRole, Colors, Controls, GlassTokens, Level,
    Levels, ListStyle, LookInput, Material, Materials, RadioStyle, Radius, SPACE, SearchStyle,
    SegmentedStyle, SidebarStyle, SliderStyle, SwitchStyle, TabBarStyle, Theme, ToggleShape,
    TopBarStyle, TypeScale, TypeStyle, theme,
};

use crate::blend::{laid_over, matched};

/// The roles that are see-through in Apple's design, or in a button's pressed state, and are used on
/// a card more than on anything else. The scrim, which covers the whole page, is black: what draws it
/// right over a card is close to it on every surface.
pub(crate) const ON_CARD: [ColorRole; 19] = [
    ColorRole::SurfacePressed,
    ColorRole::OnSurface,
    ColorRole::OnSurfaceMuted,
    ColorRole::PrimaryPressed,
    ColorRole::Scrim,
    ColorRole::Separator,
    ColorRole::Fill,
    ColorRole::Hover,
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

/// The colours that differ between the iPhone and the Mac, for one theme.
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

/// The colours both densities share, for one theme.
struct Shared {
    /// `systemBlue`, also the Mac's accent until a host feeds the user's choice.
    primary: Rgba,
    /// `systemRed`.
    danger: Rgba,
    /// A notice's danger container, opaque, from `systemRed` (the note above `LIGHT_SHARED`).
    danger_container: Rgba,
    /// The text on it, from `systemRed`.
    on_danger_container: Rgba,
    scrim: Rgba,
    /// `tertiarySystemFill`.
    fill: Rgba,
    /// The Mac's `secondarySystemFill`; `Touch` takes it for a pointer on a phone or a tablet.
    hover: Rgba,
    /// `systemFill`: an off switch's track.
    system_fill: Rgba,
    /// `systemGreen`: an on switch's track.
    green: Rgba,
    /// `systemOrange`, `systemPurple` and `systemIndigo`: icon tiles. A blue tile is `primary`.
    orange: Rgba,
    purple: Rgba,
    indigo: Rgba,
}

// iPhone: HIG and UIKit's published defaults, to verify on a device.
const TOUCH_LIGHT: Palette = Palette {
    background: rgb(242, 242, 247),
    surface: rgb(255, 255, 255),
    surface_pressed: rgb(209, 209, 214),
    on_surface: rgb(0, 0, 0),
    on_surface_muted: rgba(60, 60, 67, 153),
    outline: rgb(198, 198, 200),
    separator: rgba(60, 60, 67, 74),
    // UIKit's `tertiaryLabel`: 60, 60, 67 at 0.30 (to verify on a device).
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
    // 235, 235, 245 at 0.30 (to verify on a device).
    faint: rgba(235, 235, 245, 77),
};
// Mac: measured on Catalyst.
const COMPACT_LIGHT: Palette = Palette {
    background: rgb(236, 236, 236),
    surface: rgb(255, 255, 255),
    surface_pressed: rgba(120, 120, 128, 51),
    on_surface: rgba(0, 0, 0, 216),
    on_surface_muted: rgba(0, 0, 0, 127),
    outline: rgb(231, 231, 232),
    separator: rgba(0, 0, 0, 26),
    // `tertiaryLabel`, measured on macOS 27.3: 0, 0, 0 at 0.259.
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
    // Measured on macOS 27.3: 255, 255, 255 at 0.247.
    faint: rgba(255, 255, 255, 63),
};

// Blue, red and green are in the HIG's Color page; the rest is the Mac table. Orange, purple
// and indigo were measured on macOS 27.3 (`NSColor`, sRGB), as were blue and green.
// `systemFill` is the design's 4.4 (0.20 and 0.36). Apple has no danger container: a notice's
// is `systemRed` at 0.12 over white in light and at 0.20 over the dark `Surface` in dark, made
// opaque, with text of the red at 0.65 of its value in light and mixed 0.4 towards white in
// dark (6.14:1 and 6.09:1; derived: there is no Apple value to check them against).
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

/// White on this blue is 4.70:1, so a filled button's label reads; Apple's own blue is 3.52:1.
const PRIMARY_FILL: Rgba = rgb(0, 113, 227);
const ON_PRIMARY: Rgba = rgb(255, 255, 255);
/// The accent at 0.12 and 0.20 as a tint (estimates, to verify against the twin's selected row).
const TINT_ALPHA: u8 = 31;
const TINT_STRONG_ALPHA: u8 = 51;
/// The danger button's pressed fill is `systemRed` at 0.7 and its hover fill at 0.85, as a
/// pressed prominent button dims its fill (to verify on a device). White on `systemRed` is
/// 3.57:1 in light and 3.43:1 in dark, a recorded exception for danger labels.
const DANGER_HOVER_ALPHA: u8 = 217;
/// The fill a filled button draws, at 0.7, while it is pressed: a pressed prominent button dims
/// the fill it shows (to verify on a device).
const PRESSED_ALPHA: u8 = 179;

fn palette(dark: bool, density: Density) -> &'static Palette {
    match (density, dark) {
        (Density::Compact, false) => &COMPACT_LIGHT,
        (Density::Compact, true) => &COMPACT_DARK,
        (_, false) => &TOUCH_LIGHT,
        (_, true) => &TOUCH_DARK,
    }
}

/// `color` with its alpha set to `alpha`.
pub(crate) const fn with_alpha(color: Rgba, alpha: u8) -> Rgba {
    Rgba(color.0, color.1, color.2, alpha)
}

/// The segmented thumb: white in the light theme, and `systemGray3`'s dark value in the dark one
/// (the mock-up's, to verify on a device).
const fn segment_thumb(dark: bool) -> Rgba {
    if dark {
        rgb(99, 99, 102)
    } else {
        rgb(255, 255, 255)
    }
}

/// The accent roles: the look's own blue, or the app's accent for the theme. A filled button
/// takes the accent itself, so the app checks its label's contrast.
///
/// Every see-through colour is the one the renderer draws to Apple's result on a card ([`ON_CARD`]),
/// or one opaque colour for the text of the sidebar, which is on the pane alone.
fn colors(dark: bool, density: Density, accent: Option<Accent>) -> Colors {
    let card = palette(dark, density).surface;
    let apple = apple_colors(dark, density, accent);
    let on_pane = |role| laid_over(apple.get(role), apple.chrome);
    ON_CARD
        .into_iter()
        .fold(apple, |colors, role| {
            colors.with_role(role, matched(apple.get(role), card))
        })
        .with_role(ColorRole::OnChrome, on_pane(ColorRole::OnChrome))
        .with_role(ColorRole::OnChromeMuted, on_pane(ColorRole::OnChromeMuted))
}

/// The colours as Apple gives them.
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
    let (switch_on, switch_off) = switch_tracks(dark, density, s, primary);
    theme(dark)
        .colors
        .with_role(ColorRole::Background, p.background)
        .with_role(ColorRole::Surface, p.surface)
        .with_role(ColorRole::SurfacePressed, p.surface_pressed)
        .with_role(ColorRole::OnSurface, p.on_surface)
        .with_role(ColorRole::OnSurfaceMuted, p.on_surface_muted)
        .with_role(ColorRole::Primary, primary)
        .with_role(ColorRole::OnPrimary, ON_PRIMARY)
        .with_role(ColorRole::PrimaryPressed, with_alpha(fill, PRESSED_ALPHA))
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
        .with_role(ColorRole::OnChipOn, ON_PRIMARY)
        .with_role(ColorRole::FillPressed, p.surface_pressed)
        .with_role(ColorRole::SwitchKnob, ON_PRIMARY)
        .with_role(ColorRole::SwitchOff, switch_off)
        .with_role(ColorRole::SwitchOffHover, switch_off)
        .with_role(ColorRole::DangerContainer, s.danger_container)
        .with_role(ColorRole::OnDangerContainer, s.on_danger_container)
        // The pane's opaque fallback, so the window around a solid pane matches it.
        .with_role(ColorRole::Chrome, fallback(Tier::Panel, dark))
        .with_role(ColorRole::OnChrome, p.on_surface)
        .with_role(ColorRole::OnChromeMuted, p.on_surface_muted)
        // Apple's accent itself, not the darker button fill, with a white label: 3.52:1 in light
        // and 3.23:1 in dark, recorded as Apple's own.
        .with_role(ColorRole::SidebarSelected, primary)
        .with_role(ColorRole::OnSidebarSelected, ON_PRIMARY)
        // The accent, as in Apple's own sidebar (HIG, Sidebars).
        .with_role(ColorRole::SidebarIcon, primary)
}

/// The on and off tracks of a switch: the iPhone's `systemGreen` and `systemFill` at `Touch`;
/// at `Compact` the Mac's mini switch (L33, measured on macOS 27.3): the accent when on, and
/// `systemFill` when off, black at alpha 25 in light and white at alpha 25 in dark. The Mac's
/// off track is paler than the iPhone's, and the slider's track, which reads the same role,
/// follows it.
fn switch_tracks(dark: bool, density: Density, s: &Shared, accent: Rgba) -> (Rgba, Rgba) {
    match (density, dark) {
        (Density::Compact, false) => (accent, rgba(0, 0, 0, 25)),
        (Density::Compact, true) => (accent, rgba(255, 255, 255, 25)),
        _ => (s.green, s.system_fill),
    }
}

/// A type style of `size` dp on a line of `line` dp, at `weight`. The line height is a multiple
/// of the size.
const fn style(size: f32, line: f32, weight: u16) -> TypeStyle {
    TypeStyle::new(size, line / size).with_weight(weight)
}

const BOLD: u16 = 700;
const SEMIBOLD: u16 = 600;
const REGULAR: u16 = 400;

/// Apple's text styles by role (HIG, Typography). iPhone: Large Title bold, Headline semibold,
/// Body for body and labels, Footnote for captions. Mac: Title 2 bold, Headline bold, Body,
/// Subheadline.
fn type_scale(density: Density) -> TypeScale {
    match density {
        Density::Compact => TypeScale::new(
            style(17.0, 22.0, BOLD),
            style(13.0, 16.0, BOLD),
            style(13.0, 16.0, REGULAR),
            style(13.0, 16.0, REGULAR),
            style(11.0, 14.0, REGULAR),
        )
        // macOS Large Title 26 / 32 and Title 1 22 / 26 (to verify against the twin).
        .with_display(style(26.0, 32.0, BOLD))
        .with_number(style(22.0, 26.0, SEMIBOLD)),
        _ => TypeScale::new(
            style(34.0, 41.0, BOLD),
            style(17.0, 22.0, SEMIBOLD),
            style(17.0, 22.0, REGULAR),
            style(17.0, 22.0, REGULAR),
            style(13.0, 18.0, REGULAR),
        )
        // Large Title 34 / 41 bold, the title's own; Title 2 22 / 28 for a figure (to verify on a
        // device).
        .with_display(style(34.0, 41.0, BOLD))
        .with_number(style(22.0, 28.0, SEMIBOLD)),
    }
}

/// The group radius is 26 on the iPhone (the mock-up's reading of iOS 26, to verify) and 12 on
/// the Mac (to verify); the button radius of 6 is the Mac's (to verify). The medium radius is
/// the default look's: the tables give no value for it.
fn radius(density: Density) -> Radius {
    match density {
        Density::Compact => Radius::new(6.0, 12.0, 12.0, 999.0),
        _ => Radius::new(8.0, 12.0, 26.0, 999.0),
    }
}

/// A text field's border, 1 dp: Apple's `NSTextField` hairline, measured on the Mac and used for
/// the iPhone until it is measured there.
fn field_border(dark: bool) -> Rgba {
    if dark {
        rgb(42, 42, 43)
    } else {
        rgb(235, 235, 235)
    }
}

/// The depth levels. A card is a grouped inset group: its group radius, no line, no shadow
/// (design 8.4). A menu, a dialog and a snackbar take the values measured on the Mac (macOS 27.3,
/// `NSMenu` and `NSAlert`) and used for the iPhone until it is measured there: a menu's radius is
/// 12 and an alert's 26, no line, and one black shadow, 10 dp down, sigma 16.5, at 0.20. Apple
/// has no snackbar, so it takes the menu's values (inferred). The dark shadow fit is rough (0.23,
/// 10.5 dp down), so the dark theme uses the light values.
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

/// A bordered button's shadow on the Mac, `0 1px 1px` at 0.08 (to verify): the `Compact` lift
/// and the Mac slider knob's shadow.
const COMPACT_LIFT: ShadowStyle = ShadowStyle::new(1.0, 0.5, Rgba(0, 0, 0, 20));

/// The thumb's lift: a shadow and no line. On the iPhone it is the mock-up's `0 3px 8px` at
/// 0.12; on the Mac it is [`COMPACT_LIFT`] (both to verify).
fn lift(density: Density) -> Level {
    let shadow = match density {
        Density::Compact => COMPACT_LIFT,
        _ => ShadowStyle::new(3.0, 4.0, Rgba(0, 0, 0, 31)),
    };
    Level::new(0.0).with_shadow(shadow)
}

/// The switch on the iPhone: the 61 x 28 track measured on the iPad idiom (design 4.5; 8.3's 51 x 31
/// is the older iOS size). The 38 x 24 pill knob at an inset of 2 is the mock-up's, and no
/// widening on press: both to verify on a device. The knob's shadow is the mock-up's `0 2px 6px`
/// at 0.18.
const SWITCH: SwitchStyle = SwitchStyle::new(
    61.0,
    28.0,
    38.0,
    2.0,
    0.0,
    ShadowStyle::new(2.0, 3.0, Rgba(0, 0, 0, 46)),
);

/// The Mac's switch is the mini switch of a grouped form (L33): SwiftUI's `Toggle` in a
/// `.grouped` `Form` on macOS 27.3 is an `NSSwitch` of control size mini, a 36 x 16 capsule with
/// a white 21 x 13 capsule knob 1.5 dp inside it (measured from its drawing). The knob's faint
/// shadow is taken as the Mac's lift (to verify).
const MINI_SWITCH: SwitchStyle = SwitchStyle::new(36.0, 16.0, 21.0, 1.5, 0.0, COMPACT_LIFT);

/// The checkbox and the radio on the iPhone. iOS draws neither (HIG Toggles), so `Touch` draws
/// the Mac's forms at a touch size: a 22 dp box of radius 6 and a 22 dp ring with an 8 dp centre
/// (proposed, a choice with no iOS original). The 1.5 dp line is Soft's at this size and the 3 dp
/// mark inset is the Mac's 2 in 16 scaled to 22 (both proposed). Their empty edge is
/// `OnSurfaceMuted` (`secondaryLabel`, 3.30:1 and more), not the field's hairline (1.19:1), so
/// an empty box can be seen.
const CHECKBOX_STYLE_TOUCH: CheckboxStyle =
    CheckboxStyle::new(22.0, 6.0, 1.5, 3.0).with_border_role(ColorRole::OnSurfaceMuted);
const RADIO_TOUCH: RadioStyle =
    RadioStyle::new(22.0, 1.5, 8.0).with_border_role(ColorRole::OnSurfaceMuted);

/// The Mac's checkbox: the 16 dp box (design 4.5, measured), with a radius of 4, a 1 dp line and
/// a 2 dp mark inset (to verify). Its empty edge is `OnSurfaceMuted` (L33): the text field's
/// hairline is 1.11:1 on the dark card and 1.19:1 on the light one, which left an empty box unseen.
const CHECKBOX_STYLE_COMPACT: CheckboxStyle =
    CheckboxStyle::new(16.0, 4.0, 1.0, 2.0).with_border_role(ColorRole::OnSurfaceMuted);

/// The Mac's radio: 16 dp with a 5 dp dot, measured on macOS 27.3 (`NSButton`); the 1 dp ring is
/// the checkbox's line (to verify), in the checkbox's edge colour.
const RADIO_COMPACT: RadioStyle =
    RadioStyle::new(16.0, 1.0, 5.0).with_border_role(ColorRole::OnSurfaceMuted);

/// The slider on the iPhone: 34 dp tall, as `UISlider` on the iPad idiom (design 4.5, measured).
/// A 28 dp white thumb with the switch knob's shadow, a 4 dp track and no growth while pressed
/// are to verify on a device. The track past the thumb is `systemFill` (`SwitchOff`).
const SLIDER_TOUCH: SliderStyle = SliderStyle::new(4.0, 28.0, 28.0)
    .with_height(34.0)
    .with_track_role(ColorRole::SwitchOff)
    .with_thumb(ColorRole::SwitchKnob, Some(SWITCH.knob_shadow));

/// The Mac's slider: 16 dp tall, as `UISlider` on the Mac idiom (design 4.5). Measured on macOS
/// 27.3 (`NSSliderCell` in a 200 x 16 frame): a 20 x 16 capsule knob and a bar rect 6 dp tall.
/// The drawn track's thickness, no growth while pressed and the bordered button's lift
/// ([`COMPACT_LIFT`]) as the knob's shadow are to verify.
const SLIDER_COMPACT: SliderStyle = SliderStyle::new(6.0, 16.0, 16.0)
    .with_thumb_width(20.0)
    .with_height(16.0)
    .with_track_role(ColorRole::SwitchOff)
    .with_thumb(ColorRole::SwitchKnob, Some(COMPACT_LIFT));

/// The tab bar, for both densities (a narrow `Compact` window shows it too): 62 dp tall, equal
/// shares, a lozenge as wide as its item and 54 dp tall (inset 4, radius 27) that holds the icon
/// and the label, 22 dp icons, 26 dp above the bottom and 21 dp from the sides (design 8.7's
/// estimates). The lozenge is `Fill`, the opaque stand-in for the glass one; the label is 10 dp
/// at weight 600 (the mock-up).
const TAB_BAR: TabBarStyle = TabBarStyle::new(62.0, 0.0, 0.0, 54.0, 22.0, 26.0, 21.0)
    .with_pill_role(ColorRole::Fill)
    .with_label_in_pill()
    .with_label(10.0, SEMIBOLD);

/// The sidebar, for both densities (only a wide `Compact` window shows one): rows of 28 dp, the
/// Mac's list row, 10 dp in from the pane's sides with a radius of 8, both measured on macOS 27.3.
/// The pane is 236 dp wide, Soft's width, to verify against the twin, and floats 8 dp inside the
/// window (WWDC25 says sidebars are inset; to verify against Apple's own apps) with a radius of 8,
/// concentric with the window's measured 16. The content fills the window beside it.
const SIDEBAR: SidebarStyle =
    SidebarStyle::new(236.0, 28.0, 8.0, 10.0, 8.0, 0.0, 0.0).with_pane_radius(8.0);
/// In light a row's focus ring is in the blue of a filled button, 3.80:1 on the pane, where Apple's
/// accent is 2.84:1: a keyboard's mark has to reach 3:1. In dark the accent is 4.68:1.
const SIDEBAR_LIGHT: SidebarStyle = SIDEBAR.with_focus_role(ColorRole::PrimaryFill);

/// Targets are 44 dp on the iPhone and 24 dp on the Mac (HIG, Accessibility; the Mac's 20 pt
/// controls get a 24 dp hit area). The iPhone's 34.5 dp control height is the iPad idiom's
/// (Catalyst, a stand-in); a button draws at it and is tapped over the 44 dp target. The Mac's heights are
/// measured. A segmented control's track is 32 dp on the iPhone (`UISegmentedControl`'s measured
/// height) and 24 dp on the Mac (design 8.3's 20 dp thumb in a 2 dp inset, to verify), and its
/// chosen label is semibold. The focus ring is 3 dp outside the control with no gap; it shows only after key
/// input, so the iPhone keeps it for a hardware keyboard.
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

/// How large a glass surface is: a larger one reads thicker (design 8.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tier {
    /// A bar, a floating control or a snackbar.
    Bar,
    /// A panel of text rows: the sidebar.
    Panel,
    /// A sheet, a dialog or a menu.
    Sheet,
}

/// `fraction` (0 to 1) as the alpha of a colour.
const fn alpha(fraction: f32) -> u8 {
    (fraction * 255.0 + 0.5) as u8
}

/// `light` or `dark_value`, as the theme is.
const fn of<T: Copy>(dark: bool, light: T, dark_value: T) -> T {
    if dark { dark_value } else { light }
}

/// The rim's light: `top` at the top left corner, `rest` after it and at the bottom right, and
/// nothing on the sides (design 8.7).
const fn rim(top: f32, rest: f32) -> [GlassStop; 5] {
    [
        stop(0.0, top),
        stop(0.22, rest),
        stop(0.45, 0.0),
        stop(0.78, 0.0),
        stop(1.0, rest),
    ]
}

/// A rim as bright all round.
const fn even_rim(light: f32) -> [GlassStop; 5] {
    [
        stop(0.0, light),
        stop(0.22, light),
        stop(0.45, light),
        stop(0.78, light),
        stop(1.0, light),
    ]
}

const fn stop(position: f32, alpha: f32) -> GlassStop {
    GlassStop { position, alpha }
}

/// The solid fill drawn instead of glass. A panel's is in light its tint over the Mac's page, so that
/// the pane stands out from it, and in dark the colour the system's sidebar draws over a plain
/// window, measured on macOS 27.3.
const fn fallback(tier: Tier, dark: bool) -> Rgba {
    match tier {
        Tier::Panel => of(dark, rgb(231, 231, 232), rgb(37, 38, 40)),
        Tier::Bar | Tier::Sheet => of(dark, rgb(246, 246, 248), rgb(38, 38, 40)),
    }
}

/// The 0.5 dp edge that keeps a surface on white (measured by eye).
const EDGE_DP: f32 = 0.5;
const fn edge(dark: bool) -> Rgba {
    of(dark, rgba(0, 0, 0, 18), rgba(0, 0, 0, 71))
}
/// The edge with Increase Contrast.
const CONTRAST_EDGE_DP: f32 = 1.0;
const fn contrast_edge(dark: bool) -> Rgba {
    of(dark, rgba(0, 0, 0, 115), rgba(255, 255, 255, 115))
}

/// Apple's standard glass at the middle of the slider: design 8.7's table. The tints were measured
/// by eye for a bar, read off the system's own sidebar on macOS 27.3 for a panel, and are an
/// estimate for a sheet. The glow is 8.7's value for linear light, set by eye: its table has 0.45
/// and 0.12, of a mock-up that blends sRGB values.
fn regular(tier: Tier, dark: bool) -> GlassStyle {
    let (tint, blur_dp, glow_dp) = match tier {
        Tier::Bar => (
            of(dark, rgba(255, 255, 255, 61), rgba(40, 40, 44, 41)),
            12.0,
            14.0,
        ),
        Tier::Panel => (
            of(dark, rgba(226, 226, 229, 128), rgba(46, 47, 50, 115)),
            22.0,
            14.0,
        ),
        Tier::Sheet => (
            of(dark, rgba(255, 255, 255, 148), rgba(30, 30, 32, 143)),
            28.0,
            24.0,
        ),
    };
    let (saturation, contrast, brightness) = match (tier, dark) {
        (Tier::Bar, false) => (1.6, 1.0, 1.06),
        (Tier::Bar, true) => (1.8, 0.86, 1.1),
        (Tier::Panel, false) => (1.6, 1.0, 1.04),
        (Tier::Sheet, false) => (1.6, 1.0, 1.05),
        (Tier::Panel | Tier::Sheet, true) => (1.7, 0.9, 1.06),
    };
    let top = of(dark, 0.95, 0.42);
    GlassStyle::new(tint, fallback(tier, dark))
        .with_border(EDGE_DP, edge(dark))
        .with_blur_dp(blur_dp)
        .with_lens_dp(12.0)
        .with_saturation(saturation)
        .with_lift(contrast, brightness)
        .with_highlight(1.0, rim(top, of(dark, 0.30, 0.07)))
        .with_specular(1.5, top)
        .with_glow(glow_dp, of(dark, 0.07, 0.03))
}

/// Apple's clear glass. Dark: measured on macOS's glass at its clearest end (design 8.7). Light: an
/// estimate, the same glass under a white tint. A larger surface has the same.
fn clear(tier: Tier, dark: bool) -> GlassStyle {
    let tint = of(dark, rgba(255, 255, 255, 77), rgba(53, 52, 50, 200));
    GlassStyle::new(tint, fallback(tier, dark))
        .with_blur_dp(0.5)
        .with_lens_dp(6.75)
        .with_highlight(1.0, even_rim(of(dark, 0.25, 0.04)))
        .with_glow(7.0, of(dark, 0.05, 0.006))
}

/// The blur and the tint of the standard glass, with no lens and no light at the rim.
fn blur(tier: Tier, dark: bool) -> GlassStyle {
    regular(tier, dark)
        .with_lens_dp(0.0)
        .with_highlight(0.0, even_rim(0.0))
        .with_specular(0.0, 0.0)
        .with_glow(0.0, 0.0)
}

/// How much of its tint a glass keeps at the clear end of the slider (an estimate, until Apple's
/// glass at its slider's ends is fitted).
const CLEAR_END_SHARE: f32 = 0.25;

/// The alpha of a glass's tint at the tinted end (an estimate): the design's first, frosted tints
/// for a bar, 0.60 in light and 0.70 in dark, and more for a larger surface, whose tint at the middle
/// is close to those. The dark clear glass starts above them.
fn tinted_end_alpha(material: GlassMaterial, tier: Tier, dark: bool) -> u8 {
    match (material, tier) {
        (GlassMaterial::Clear, _) => alpha(of(dark, 0.60, 0.90)),
        (_, Tier::Bar) => alpha(of(dark, 0.60, 0.70)),
        (_, Tier::Panel | Tier::Sheet) => alpha(of(dark, 0.80, 0.85)),
    }
}

/// The tokens of `material`: the glass at the middle of the slider and at its two ends. The ends
/// differ from the middle in their tint alone; each is a whole style, so another number moves with
/// the slider as soon as an end has another value for it.
fn glass_tokens(material: GlassMaterial, tier: Tier, dark: bool) -> GlassTokens {
    let standard = match material {
        GlassMaterial::Clear => clear(tier, dark),
        GlassMaterial::Blur => blur(tier, dark),
        _ => regular(tier, dark),
    };
    let tinted = |alpha: u8| {
        let mut end = standard;
        end.tint = with_alpha(standard.tint, alpha);
        end
    };
    let clear_alpha = f32::from(standard.tint.3) * CLEAR_END_SHARE;
    GlassTokens::new(standard)
        .with_clear(tinted(clear_alpha.round() as u8))
        .with_tinted(tinted(tinted_end_alpha(material, tier, dark)))
}

/// The glass with Reduce Transparency: frostier, as Apple describes its own (WWDC25). A wide blur
/// under a heavy tint, with no lens and no light at the rim, at every level and for every material.
/// Estimates until a capture of the system's.
fn frosted(tier: Tier, dark: bool) -> GlassTokens {
    let tint = match tier {
        Tier::Panel => with_alpha(
            of(dark, rgb(226, 226, 229), rgb(46, 47, 50)),
            alpha(of(dark, 0.80, 0.85)),
        ),
        Tier::Bar | Tier::Sheet => of(
            dark,
            rgba(255, 255, 255, alpha(0.80)),
            rgba(30, 30, 32, alpha(0.85)),
        ),
    };
    GlassTokens::new(
        GlassStyle::new(tint, fallback(tier, dark))
            .with_border(EDGE_DP, edge(dark))
            .with_blur_dp(28.0)
            .with_saturation(of(dark, 1.6, 1.7))
            .with_lift(of(dark, 1.0, 0.9), of(dark, 1.05, 1.06)),
    )
}

/// The opaque fallback fill in place of glass: with Increase Contrast, which gives it a 1 dp edge,
/// and with power saving.
fn opaque(tier: Tier, input: LookInput) -> GlassTokens {
    let fill = fallback(tier, input.dark);
    let style = GlassStyle::new(fill, fill);
    GlassTokens::new(if input.increase_contrast {
        style.with_border(CONTRAST_EDGE_DP, contrast_edge(input.dark))
    } else {
        style
    })
}

/// A glass surface of `tier`. The settings of the device win over the app's choices: Increase
/// Contrast and power saving over Reduce Transparency, and all three over the material.
fn glass_surface(tier: Tier, input: LookInput) -> Material {
    Material::Glass(if input.increase_contrast || input.power_saving {
        opaque(tier, input)
    } else if input.reduce_transparency {
        frosted(tier, input.dark)
    } else {
        glass_tokens(input.glass_material, tier, input.dark)
    })
}

/// Bars, floating controls, sheets, the sidebar and the snackbar are glass; a card, a grouped inset
/// group, stays a solid `Surface` (HIG, Materials: not in the content layer).
fn materials(input: LookInput) -> Materials {
    Materials::new(
        glass_surface(Tier::Bar, input),
        glass_surface(Tier::Bar, input),
        glass_surface(Tier::Sheet, input),
        Material::Solid(ColorRole::Surface),
    )
    .with_sidebar(glass_surface(Tier::Panel, input))
    .with_snackbar(glass_surface(Tier::Bar, input))
}

/// The Glass look's theme for `input`.
pub(crate) fn glass_theme(input: LookInput) -> Theme {
    let radius = radius(input.density);
    Theme::new(
        colors(input.dark, input.density, input.accent),
        type_scale(input.density),
        SPACE,
        radius,
    )
    .with_controls(controls(input.dark, input.density))
    .with_materials(materials(input))
    .with_levels(levels(input.density))
}
