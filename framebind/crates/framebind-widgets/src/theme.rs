//! The theme types: the colour roles, the type scale, the spacing steps, the corner radii and the
//! [`Theme`] that holds them with the controls, materials and levels. The default look
//! ([`DEFAULT_LOOK`](crate::DEFAULT_LOOK), Soft) makes the values; [`default_theme`] gives its Touch
//! theme.

use framebind_core::{Density, Rgba, TextStyle};

use crate::controls::{Controls, TOUCH_CONTROLS};
use crate::level::Levels;
use crate::look::LookInput;
use crate::material::Materials;
use crate::soft::soft_theme;

/// A named color of the theme. Widgets take a role and resolve it with [`Colors::get`] on a theme
/// they read through a [`ThemeSource`](crate::ThemeSource) inside a binding, so a theme or look
/// switch repaints them. More roles may come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ColorRole {
    /// The screen behind everything.
    Background,
    /// Cards, fields and other raised areas.
    Surface,
    /// A surface while it is pressed.
    SurfacePressed,
    /// Text and icons on a surface or the background.
    OnSurface,
    /// Secondary text and icons on a surface, such as hints and captions.
    OnSurfaceMuted,
    /// The accent: filled buttons, focus rings, the caret.
    Primary,
    /// Text and icons on the primary color. Under an app's accent the built-in looks set it to
    /// [`on_accent`](crate::on_accent) of the accent, so it reaches 4.5:1 on it.
    OnPrimary,
    /// The primary color while pressed.
    PrimaryPressed,
    /// Borders and dividers.
    Outline,
    /// Errors and destructive actions.
    Danger,
    /// The translucent shade over the screen behind a modal surface (a dialog).
    Scrim,
    /// Lines between rows and sections. A look may draw them lighter than [`ColorRole::Outline`],
    /// which frames controls.
    Separator,
    /// The fill of a quiet control: a bordered button, a segmented track, an off switch.
    Fill,
    /// A control while the pointer is over it: a control with no fill of its own, and an empty box
    /// or a quiet button over its fill. It may be see-through.
    Hover,
    /// The focus ring. A look sets it wholly see-through for no ring, as Glass does in a window
    /// that is not the active one.
    Focus,
    /// The container of a filled button, which a look may make darker than [`ColorRole::Primary`]
    /// so that its label reads.
    PrimaryFill,
    /// The border of a text field, and later the off track of a switch and a checkbox's border.
    /// A look may draw it stronger than [`ColorRole::Outline`] so that a control's edge reads
    /// at 3:1.
    FieldBorder,
    /// The container of a [`ButtonVariant::Danger`](crate::ButtonVariant::Danger) button. It is
    /// a fill, so a look may draw it darker than [`ColorRole::Danger`], which colours text.
    DangerFill,
    /// The danger button's container while the pointer is over it.
    DangerHover,
    /// The danger button's container while it is pressed, and the colour of its line.
    DangerPressed,
    /// Text and icons on the danger fill. It is a role of its own, as an app accent whose
    /// [`ColorRole::OnPrimary`] is dark would otherwise put a dark label on red.
    OnDanger,
    /// The sunken track of a [`segmented`](crate::segmented) control.
    SegmentTrack,
    /// The raised thumb under the chosen segment.
    SegmentThumb,
    /// The label of an unchosen segment. The chosen one reads in [`ColorRole::OnSurface`].
    OnSegmentTrack,
    /// The accent on controls: an on switch's track, a checked box. A look may draw it stronger than [`ColorRole::Primary`], which colours text, so that the control's edge reads at 3:1 on the surface.
    ControlAccent,
    /// The track of an on switch. It follows the accent in the default look and is a colour of its own in a look whose switches are not the accent.
    SwitchOn,
    /// The fill of a list row's icon tile, in blue. A look that does not colour its tiles draws every tile role as the same quiet fill.
    TileBlue,
    /// The fill of an icon tile, in orange.
    TileOrange,
    /// The fill of an icon tile, in purple.
    TilePurple,
    /// The fill of an icon tile, in indigo.
    TileIndigo,
    /// The fill of an icon tile, in green.
    TileGreen,
    /// The symbol on an icon tile.
    OnTile,
    /// The border of a text or search field while the pointer is over it.
    FieldBorderHover,
    /// The accent at a low strength: a selected row, a selected tab's pill.
    AccentTint,
    /// The accent at a higher strength: a pressed selected row, a field's focus halo.
    AccentTintStrong,
    /// Placeholders, chevrons, the count beside a chevron and disabled text. It is under 3:1 on the surface, so nothing that carries information uses it, and Increase Contrast does not change it.
    OnSurfaceFaint,
    /// An icon beside text, on a surface.
    Icon,
    /// The fill of a chosen chip.
    ChipOn,
    /// The label of a chosen chip.
    OnChipOn,
    /// A row, a chip or a tab pill while it is pressed. A step stronger than [`ColorRole::Fill`], which hover uses.
    FillPressed,
    /// The knob of a switch. It is a role of its own because an accent whose [`ColorRole::OnPrimary`] is dark would otherwise give a dark knob.
    SwitchKnob,
    /// The track of an off switch. A look may draw it stronger than a field's border so that the track reads at 3:1.
    SwitchOff,
    /// The track of an off switch while the pointer is over it.
    SwitchOffHover,
    /// The container of a message about an error: a [`notice`](crate::notice) in the danger
    /// tone. A quiet tint of the look's red, so the box reads as a message, not as a button.
    DangerContainer,
    /// Text and buttons' labels on [`ColorRole::DangerContainer`], at least 4.5:1 on it.
    OnDangerContainer,
    /// The window's own surface around its content: what a [`sidebar`](fn@crate::sidebar)'s pane is
    /// filled with, and the box an app paints behind the sidebar.
    Chrome,
    /// Text on [`ColorRole::Chrome`]: the labels of a sidebar's rows.
    OnChrome,
    /// Secondary text on [`ColorRole::Chrome`]: a sidebar's title.
    OnChromeMuted,
    /// The fill of a sidebar's selected row.
    SidebarSelected,
    /// Text and icons on [`ColorRole::SidebarSelected`].
    OnSidebarSelected,
    /// The icon of a sidebar's row that is not selected. A look may draw it in its accent.
    SidebarIcon,
}

/// One color per [`ColorRole`], for the light or the dark theme. Get one from [`default_theme`]; more
/// fields come with more roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Colors {
    /// [`ColorRole::Background`]. The Apple shell's `HostView` repeats the light and the dark
    /// value as its layer's colour until the first frame is presented (`pageColor` in
    /// `apple/FramebindHost/Sources/FramebindHost/iOS/HostView.swift`); a `framebind-apple` test
    /// reads both files, so a change here fails it until the Swift side follows.
    pub background: Rgba,
    /// [`ColorRole::Surface`].
    pub surface: Rgba,
    /// [`ColorRole::SurfacePressed`].
    pub surface_pressed: Rgba,
    /// [`ColorRole::OnSurface`].
    pub on_surface: Rgba,
    /// [`ColorRole::OnSurfaceMuted`].
    pub on_surface_muted: Rgba,
    /// [`ColorRole::Primary`].
    pub primary: Rgba,
    /// [`ColorRole::OnPrimary`].
    pub on_primary: Rgba,
    /// [`ColorRole::PrimaryPressed`].
    pub primary_pressed: Rgba,
    /// [`ColorRole::Outline`].
    pub outline: Rgba,
    /// [`ColorRole::Danger`].
    pub danger: Rgba,
    /// [`ColorRole::Scrim`].
    pub scrim: Rgba,
    /// [`ColorRole::Separator`].
    pub separator: Rgba,
    /// [`ColorRole::Fill`].
    pub fill: Rgba,
    /// [`ColorRole::Hover`].
    pub hover: Rgba,
    /// [`ColorRole::Focus`].
    pub focus: Rgba,
    /// [`ColorRole::PrimaryFill`].
    pub primary_fill: Rgba,
    /// [`ColorRole::FieldBorder`].
    pub field_border: Rgba,
    /// [`ColorRole::DangerFill`].
    pub danger_fill: Rgba,
    /// [`ColorRole::DangerHover`].
    pub danger_hover: Rgba,
    /// [`ColorRole::DangerPressed`].
    pub danger_pressed: Rgba,
    /// [`ColorRole::OnDanger`].
    pub on_danger: Rgba,
    /// [`ColorRole::SegmentTrack`].
    pub segment_track: Rgba,
    /// [`ColorRole::SegmentThumb`].
    pub segment_thumb: Rgba,
    /// [`ColorRole::OnSegmentTrack`].
    pub on_segment_track: Rgba,
    /// [`ColorRole::ControlAccent`].
    pub control_accent: Rgba,
    /// [`ColorRole::SwitchOn`].
    pub switch_on: Rgba,
    /// [`ColorRole::TileBlue`].
    pub tile_blue: Rgba,
    /// [`ColorRole::TileOrange`].
    pub tile_orange: Rgba,
    /// [`ColorRole::TilePurple`].
    pub tile_purple: Rgba,
    /// [`ColorRole::TileIndigo`].
    pub tile_indigo: Rgba,
    /// [`ColorRole::TileGreen`].
    pub tile_green: Rgba,
    /// [`ColorRole::OnTile`].
    pub on_tile: Rgba,
    /// [`ColorRole::FieldBorderHover`].
    pub field_border_hover: Rgba,
    /// [`ColorRole::AccentTint`].
    pub accent_tint: Rgba,
    /// [`ColorRole::AccentTintStrong`].
    pub accent_tint_strong: Rgba,
    /// [`ColorRole::OnSurfaceFaint`].
    pub on_surface_faint: Rgba,
    /// [`ColorRole::Icon`].
    pub icon: Rgba,
    /// [`ColorRole::ChipOn`].
    pub chip_on: Rgba,
    /// [`ColorRole::OnChipOn`].
    pub on_chip_on: Rgba,
    /// [`ColorRole::FillPressed`].
    pub fill_pressed: Rgba,
    /// [`ColorRole::SwitchKnob`].
    pub switch_knob: Rgba,
    /// [`ColorRole::SwitchOff`].
    pub switch_off: Rgba,
    /// [`ColorRole::SwitchOffHover`].
    pub switch_off_hover: Rgba,
    /// [`ColorRole::DangerContainer`].
    pub danger_container: Rgba,
    /// [`ColorRole::OnDangerContainer`].
    pub on_danger_container: Rgba,
    /// [`ColorRole::Chrome`].
    pub chrome: Rgba,
    /// [`ColorRole::OnChrome`].
    pub on_chrome: Rgba,
    /// [`ColorRole::OnChromeMuted`].
    pub on_chrome_muted: Rgba,
    /// [`ColorRole::SidebarSelected`].
    pub sidebar_selected: Rgba,
    /// [`ColorRole::OnSidebarSelected`].
    pub on_sidebar_selected: Rgba,
    /// [`ColorRole::SidebarIcon`].
    pub sidebar_icon: Rgba,
}

impl Colors {
    /// The color for `role`.
    pub fn get(&self, role: ColorRole) -> Rgba {
        match role {
            ColorRole::Background => self.background,
            ColorRole::Surface => self.surface,
            ColorRole::SurfacePressed => self.surface_pressed,
            ColorRole::OnSurface => self.on_surface,
            ColorRole::OnSurfaceMuted => self.on_surface_muted,
            ColorRole::Primary => self.primary,
            ColorRole::OnPrimary => self.on_primary,
            ColorRole::PrimaryPressed => self.primary_pressed,
            ColorRole::Outline => self.outline,
            ColorRole::Danger => self.danger,
            ColorRole::Scrim => self.scrim,
            ColorRole::Separator => self.separator,
            ColorRole::Fill => self.fill,
            ColorRole::Hover => self.hover,
            ColorRole::Focus => self.focus,
            ColorRole::PrimaryFill => self.primary_fill,
            ColorRole::FieldBorder => self.field_border,
            ColorRole::DangerFill => self.danger_fill,
            ColorRole::DangerHover => self.danger_hover,
            ColorRole::DangerPressed => self.danger_pressed,
            ColorRole::OnDanger => self.on_danger,
            ColorRole::SegmentTrack => self.segment_track,
            ColorRole::SegmentThumb => self.segment_thumb,
            ColorRole::OnSegmentTrack => self.on_segment_track,
            ColorRole::ControlAccent => self.control_accent,
            ColorRole::SwitchOn => self.switch_on,
            ColorRole::TileBlue => self.tile_blue,
            ColorRole::TileOrange => self.tile_orange,
            ColorRole::TilePurple => self.tile_purple,
            ColorRole::TileIndigo => self.tile_indigo,
            ColorRole::TileGreen => self.tile_green,
            ColorRole::OnTile => self.on_tile,
            ColorRole::FieldBorderHover => self.field_border_hover,
            ColorRole::AccentTint => self.accent_tint,
            ColorRole::AccentTintStrong => self.accent_tint_strong,
            ColorRole::OnSurfaceFaint => self.on_surface_faint,
            ColorRole::Icon => self.icon,
            ColorRole::ChipOn => self.chip_on,
            ColorRole::OnChipOn => self.on_chip_on,
            ColorRole::FillPressed => self.fill_pressed,
            ColorRole::SwitchKnob => self.switch_knob,
            ColorRole::SwitchOff => self.switch_off,
            ColorRole::SwitchOffHover => self.switch_off_hover,
            ColorRole::DangerContainer => self.danger_container,
            ColorRole::OnDangerContainer => self.on_danger_container,
            ColorRole::Chrome => self.chrome,
            ColorRole::OnChrome => self.on_chrome,
            ColorRole::OnChromeMuted => self.on_chrome_muted,
            ColorRole::SidebarSelected => self.sidebar_selected,
            ColorRole::OnSidebarSelected => self.on_sidebar_selected,
            ColorRole::SidebarIcon => self.sidebar_icon,
        }
    }

    /// This set with `role`'s color replaced by `color`: build a set of your own from
    /// [`default_theme`]'s, one role at a time.
    pub const fn with_role(mut self, role: ColorRole, color: Rgba) -> Self {
        match role {
            ColorRole::Background => self.background = color,
            ColorRole::Surface => self.surface = color,
            ColorRole::SurfacePressed => self.surface_pressed = color,
            ColorRole::OnSurface => self.on_surface = color,
            ColorRole::OnSurfaceMuted => self.on_surface_muted = color,
            ColorRole::Primary => self.primary = color,
            ColorRole::OnPrimary => self.on_primary = color,
            ColorRole::PrimaryPressed => self.primary_pressed = color,
            ColorRole::Outline => self.outline = color,
            ColorRole::Danger => self.danger = color,
            ColorRole::Scrim => self.scrim = color,
            ColorRole::Separator => self.separator = color,
            ColorRole::Fill => self.fill = color,
            ColorRole::Hover => self.hover = color,
            ColorRole::Focus => self.focus = color,
            ColorRole::PrimaryFill => self.primary_fill = color,
            ColorRole::FieldBorder => self.field_border = color,
            ColorRole::DangerFill => self.danger_fill = color,
            ColorRole::DangerHover => self.danger_hover = color,
            ColorRole::DangerPressed => self.danger_pressed = color,
            ColorRole::OnDanger => self.on_danger = color,
            ColorRole::SegmentTrack => self.segment_track = color,
            ColorRole::SegmentThumb => self.segment_thumb = color,
            ColorRole::OnSegmentTrack => self.on_segment_track = color,
            ColorRole::ControlAccent => self.control_accent = color,
            ColorRole::SwitchOn => self.switch_on = color,
            ColorRole::TileBlue => self.tile_blue = color,
            ColorRole::TileOrange => self.tile_orange = color,
            ColorRole::TilePurple => self.tile_purple = color,
            ColorRole::TileIndigo => self.tile_indigo = color,
            ColorRole::TileGreen => self.tile_green = color,
            ColorRole::OnTile => self.on_tile = color,
            ColorRole::FieldBorderHover => self.field_border_hover = color,
            ColorRole::AccentTint => self.accent_tint = color,
            ColorRole::AccentTintStrong => self.accent_tint_strong = color,
            ColorRole::OnSurfaceFaint => self.on_surface_faint = color,
            ColorRole::Icon => self.icon = color,
            ColorRole::ChipOn => self.chip_on = color,
            ColorRole::OnChipOn => self.on_chip_on = color,
            ColorRole::FillPressed => self.fill_pressed = color,
            ColorRole::SwitchKnob => self.switch_knob = color,
            ColorRole::SwitchOff => self.switch_off = color,
            ColorRole::SwitchOffHover => self.switch_off_hover = color,
            ColorRole::DangerContainer => self.danger_container = color,
            ColorRole::OnDangerContainer => self.on_danger_container = color,
            ColorRole::Chrome => self.chrome = color,
            ColorRole::OnChrome => self.on_chrome = color,
            ColorRole::OnChromeMuted => self.on_chrome_muted = color,
            ColorRole::SidebarSelected => self.sidebar_selected = color,
            ColorRole::OnSidebarSelected => self.on_sidebar_selected = color,
            ColorRole::SidebarIcon => self.sidebar_icon = color,
        }
        self
    }
}

/// A text style: size in dp, line height as a multiple of the size, and the font weight. Turn it
/// into the text engine's style with [`TypeStyle::text_style`]. Get one from
/// [`TypeScale::get`]; more fields may come. The default look's weights are 400, 500 and 600,
/// plus the user's bold-text adjustment.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TypeStyle {
    /// Font size in dp, before the user's font scale.
    pub size: f32,
    /// Line height as a multiple of `size`.
    pub line_height: f32,
    /// The font weight, as [`TextStyle::weight`] numbers it: 400 regular, 700 bold.
    pub weight: u16,
}

/// The regular font weight, as CSS and OpenType number it.
const REGULAR_WEIGHT: u16 = 400;

impl TypeStyle {
    /// A style of `size` dp with a line height of `line_height` times the size, at the regular
    /// weight (400).
    pub const fn new(size: f32, line_height: f32) -> Self {
        Self {
            size,
            line_height,
            weight: REGULAR_WEIGHT,
        }
    }

    /// This style with [`TypeStyle::weight`] set.
    #[must_use]
    pub const fn with_weight(mut self, weight: u16) -> Self {
        self.weight = weight;
        self
    }

    /// This size, line height and weight as the text engine's style, with every other text
    /// setting at its default: what a custom widget passes to
    /// [`BuildCx::text`](framebind_core::BuildCx::text) or the canvas painter for a
    /// [`TypeRole`].
    pub fn text_style(self) -> TextStyle {
        TextStyle::new(self.size)
            .with_line_height(self.line_height)
            .with_weight(self.weight)
    }

    /// The height of one line before the user's font scale, in dp.
    pub(crate) fn line_dp(self) -> f32 {
        self.size * self.line_height
    }
}

/// A named text style of the theme. More roles may come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TypeRole {
    /// A page's large title, above [`TypeRole::Title`]. Text in it is a heading.
    Display,
    /// A screen's title.
    Title,
    /// A section heading.
    Headline,
    /// Running text.
    Body,
    /// Buttons, tabs and other controls.
    Label,
    /// Small supporting text.
    Caption,
    /// A large figure: a counter, a statistic. It is a plain figure, not a heading.
    Number,
}

/// One [`TypeStyle`] per [`TypeRole`]. Get it from [`default_theme`]; more fields come with more roles.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TypeScale {
    /// [`TypeRole::Display`].
    pub display: TypeStyle,
    /// [`TypeRole::Title`].
    pub title: TypeStyle,
    /// [`TypeRole::Headline`].
    pub headline: TypeStyle,
    /// [`TypeRole::Body`].
    pub body: TypeStyle,
    /// [`TypeRole::Label`].
    pub label: TypeStyle,
    /// [`TypeRole::Caption`].
    pub caption: TypeStyle,
    /// [`TypeRole::Number`].
    pub number: TypeStyle,
}

impl TypeScale {
    /// A scale from the style of each of five roles, largest first. [`TypeRole::Display`] and
    /// [`TypeRole::Number`] take the `title` style until [`TypeScale::with_display`] and
    /// [`TypeScale::with_number`] set them.
    pub const fn new(
        title: TypeStyle,
        headline: TypeStyle,
        body: TypeStyle,
        label: TypeStyle,
        caption: TypeStyle,
    ) -> Self {
        Self {
            display: title,
            title,
            headline,
            body,
            label,
            caption,
            number: title,
        }
    }

    /// This scale with [`TypeScale::display`] set.
    #[must_use]
    pub const fn with_display(mut self, style: TypeStyle) -> Self {
        self.display = style;
        self
    }

    /// This scale with [`TypeScale::number`] set.
    #[must_use]
    pub const fn with_number(mut self, style: TypeStyle) -> Self {
        self.number = style;
        self
    }

    /// The style for `role`.
    pub fn get(&self, role: TypeRole) -> TypeStyle {
        match role {
            TypeRole::Display => self.display,
            TypeRole::Title => self.title,
            TypeRole::Headline => self.headline,
            TypeRole::Body => self.body,
            TypeRole::Label => self.label,
            TypeRole::Caption => self.caption,
            TypeRole::Number => self.number,
        }
    }
}

/// Spacing steps in dp, smallest to largest: the only gaps and paddings a widget uses
/// ([`SPACE`]). More steps may come.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Space {
    /// The smallest step.
    pub xs: f32,
    /// The second step.
    pub s: f32,
    /// The middle step: a field's top and bottom padding.
    pub m: f32,
    /// The fourth step: a card's padding.
    pub l: f32,
    /// The largest step: a dialog's padding.
    pub xl: f32,
}

impl Space {
    /// Steps of `xs`, `s`, `m`, `l` and `xl` dp.
    pub const fn new(xs: f32, s: f32, m: f32, l: f32, xl: f32) -> Self {
        Self { xs, s, m, l, xl }
    }
}

/// Corner radii in dp, smallest to largest: the only radii a widget uses ([`RADIUS`]). More
/// steps may come.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Radius {
    /// Small corners (a snackbar).
    pub s: f32,
    /// Medium corners: fields and menus.
    pub m: f32,
    /// Large corners: cards.
    pub l: f32,
    /// Large enough to round any box into a pill.
    pub full: f32,
}

impl Radius {
    /// Radii of `s`, `m`, `l` and `full` dp.
    pub const fn new(s: f32, m: f32, l: f32, full: f32) -> Self {
        Self { s, m, l, full }
    }
}

/// The spacing steps: `xs` 4, `s` 8, `m` 12, `l` 16 and `xl` 24 dp, the 4 dp base of the default
/// look.
pub const SPACE: Space = Space {
    xs: 4.0,
    s: 8.0,
    m: 12.0,
    l: 16.0,
    xl: 24.0,
};

/// The corner radii of the default look at `Density::Touch`: `s` 8, `m` 12, `l` 16 dp, and
/// `full` 999 (a pill). Its `Compact` radii are 6, 8 and 12.
pub const RADIUS: Radius = Radius {
    s: 8.0,
    m: 12.0,
    l: 16.0,
    full: 999.0,
};

/// Every token of a theme: get the default look's with [`default_theme`], or the installed look's
/// through a [`ThemeSource`](crate::ThemeSource). More tokens may come.
///
/// The widgets read the theme of the installed look ([`set_look`](crate::set_look)), so a `Theme`
/// value an app changes changes nothing on screen unless a [`Look`](crate::Look) returns it. An
/// app builds one outside the crate from [`Theme::new`] and the `with_` copies, or changes the
/// public fields of one it was given.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Theme {
    /// One color per [`ColorRole`].
    pub colors: Colors,
    /// One text style per [`TypeRole`].
    pub type_scale: TypeScale,
    /// The spacing steps ([`SPACE`]).
    pub space: Space,
    /// The corner radii ([`RADIUS`]).
    pub radius: Radius,
    /// The sizes and shapes of controls ([`TOUCH_CONTROLS`] in the default look).
    pub controls: Controls,
    /// What each [`MaterialRole`](crate::MaterialRole) is made of (solid `Surface` in the default
    /// look).
    pub materials: Materials,
    /// The radius, line and shadow of a card, a menu, a snackbar and a dialog
    /// ([`Levels::standard`] in the default look).
    pub levels: Levels,
}

impl Theme {
    /// A theme from its parts, with [`TOUCH_CONTROLS`], solid [`Materials`] and the light
    /// theme's [`Levels::standard`]; change those with [`Theme::with_controls`],
    /// [`Theme::with_materials`] and [`Theme::with_levels`]. The levels do not follow the dark
    /// theme here, because the constructor does not know which theme it builds: a look that
    /// makes a dark theme from this constructor sets `with_levels(Levels::standard(true))` for
    /// the deeper shadow. The widgets use the theme of the installed look, not this value,
    /// unless a [`Look`](crate::Look) returns it.
    pub const fn new(colors: Colors, type_scale: TypeScale, space: Space, radius: Radius) -> Self {
        Self {
            colors,
            type_scale,
            space,
            radius,
            controls: TOUCH_CONTROLS,
            materials: Materials::SOLID,
            levels: Levels::standard(false),
        }
    }

    /// This theme with [`Theme::controls`] set.
    #[must_use]
    pub const fn with_controls(mut self, controls: Controls) -> Self {
        self.controls = controls;
        self
    }

    /// This theme with [`Theme::materials`] set.
    #[must_use]
    pub const fn with_materials(mut self, materials: Materials) -> Self {
        self.materials = materials;
        self
    }

    /// This theme with [`Theme::levels`] set.
    #[must_use]
    pub const fn with_levels(mut self, levels: Levels) -> Self {
        self.levels = levels;
        self
    }
}

/// `color` with its alpha multiplied by `alpha` (0..=1), rounded to the nearest step. At 1 it is
/// `color` exactly.
pub(crate) fn faded(color: Rgba, alpha: f32) -> Rgba {
    let Rgba(r, g, b, a) = color;
    Rgba(
        r,
        g,
        b,
        (f32::from(a) * alpha.clamp(0.0, 1.0)).round() as u8,
    )
}

/// The default look's theme for the light or the `dark` theme at `Density::Touch`, with no
/// accent of the app's and no display setting asked for. It leaves out the installed look
/// ([`set_look`](crate::set_look)), the density, a [`theme_override`](crate::theme_override)
/// and the stronger-contrast setting, so it is for a test or a painter with no element tree. A
/// widget takes [`theme_source`](crate::theme_source) while it is built and calls its `get`.
pub fn default_theme(dark: bool) -> Theme {
    soft_theme(LookInput::new(dark, Density::Touch, false, false, false))
}
