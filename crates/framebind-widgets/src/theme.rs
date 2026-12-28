//! The theme types: colour roles, type scale, spacing, corner radii and the [`Theme`] that holds
//! them.

use framebind_core::{Density, Rgba, TextStyle};

use crate::controls::{Controls, TOUCH_CONTROLS};
use crate::level::Levels;
use crate::look::LookInput;
use crate::material::Materials;
use crate::soft::soft_theme;

/// A named colour of the theme. Resolve it with [`Colors::get`] on a theme read inside a binding,
/// so that a new theme repaints the widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    /// Text and icons on the primary colour.
    OnPrimary,
    /// The primary colour while pressed.
    PrimaryPressed,
    /// Borders and dividers.
    Outline,
    /// Errors and destructive actions.
    Danger,
    /// The shade over the screen behind a dialog.
    Scrim,
    /// Lines between rows and sections. [`ColorRole::Outline`] frames controls.
    Separator,
    /// The fill of a quiet surface, such as a notice or an avatar.
    Fill,
    /// Drawn over a control while the pointer is over it. It may be see-through.
    Hover,
    /// The focus ring. A fully transparent colour draws none.
    Focus,
    /// The container of a filled button. A look may make it darker than [`ColorRole::Primary`] for
    /// the label's contrast.
    PrimaryFill,
    /// The border of a text field, a checkbox and a radio. It should reach 3:1 against the surface.
    FieldBorder,
    /// The container of a [`ButtonVariant::Danger`](crate::ButtonVariant::Danger) button.
    /// [`ColorRole::Danger`] colours text.
    DangerFill,
    /// The danger button's container while the pointer is over it.
    DangerHover,
    /// The danger button's container while it is pressed, and its line.
    DangerPressed,
    /// Text and icons on the danger fill.
    OnDanger,
    /// The sunken track of a [`segmented`](crate::segmented) control.
    SegmentTrack,
    /// The raised thumb under the chosen segment.
    SegmentThumb,
    /// The label of an unchosen segment.
    OnSegmentTrack,
    /// The accent on controls, such as a checked box. It should reach 3:1 against the surface.
    ControlAccent,
    /// The track of a switch that is on.
    SwitchOn,
    /// The blue fill of a list row's icon tile. Some looks draw all tile roles alike.
    TileBlue,
    /// The orange fill of an icon tile.
    TileOrange,
    /// The purple fill of an icon tile.
    TilePurple,
    /// The indigo fill of an icon tile.
    TileIndigo,
    /// The green fill of an icon tile.
    TileGreen,
    /// The symbol on an icon tile.
    OnTile,
    /// The border of a text or search field while the pointer is over it.
    FieldBorderHover,
    /// A light tint of the accent, such as behind a selected row.
    AccentTint,
    /// A stronger tint of the accent, such as behind a selected row that is pressed.
    AccentTintStrong,
    /// Placeholders of little weight, chevrons and disabled text. Its contrast is below 3:1, so do
    /// not use it for information.
    OnSurfaceFaint,
    /// An icon beside text, on a surface.
    Icon,
    /// The fill of a chosen chip.
    ChipOn,
    /// The label of a chosen chip.
    OnChipOn,
    /// A row, a chip or a tab pill while it is pressed.
    FillPressed,
    /// The knob of a switch.
    SwitchKnob,
    /// The track of a switch that is off. It should reach 3:1 against the surface.
    SwitchOff,
    /// The track of a switch that is off while the pointer is over it.
    SwitchOffHover,
    /// The container of an error message ([`notice`](crate::notice)).
    DangerContainer,
    /// Text on [`ColorRole::DangerContainer`].
    OnDangerContainer,
    /// The window's own surface around its content, such as a [`sidebar`](fn@crate::sidebar)'s
    /// pane.
    Chrome,
    /// Text on [`ColorRole::Chrome`]: the labels of a sidebar's rows.
    OnChrome,
    /// Secondary text on [`ColorRole::Chrome`]: a sidebar's title.
    OnChromeMuted,
    /// The fill of a sidebar's selected row.
    SidebarSelected,
    /// Text and icons on [`ColorRole::SidebarSelected`].
    OnSidebarSelected,
    /// The icon of a sidebar row that is not selected.
    SidebarIcon,
}

/// One colour per [`ColorRole`]. Start from [`default_theme`]'s and change it with
/// [`Colors::with_role`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Colors {
    /// [`ColorRole::Background`].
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
    /// The colour for `role`.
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

    /// These colours with the one for `role` replaced.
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

/// A text style of the theme. [`TypeStyle::text_style`] turns it into the text engine's.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TypeStyle {
    /// Font size in dp, before the user's font scale.
    pub size: f32,
    /// Line height as a multiple of `size`.
    pub line_height: f32,
    /// The font weight: 400 is regular, 700 bold. The user's bold text setting adds to it.
    pub weight: u16,
}

const REGULAR_WEIGHT: u16 = 400;

impl TypeStyle {
    /// A style of `size` dp with lines `line_height` times as tall, at weight 400.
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

    /// The same as a [`TextStyle`], for [`BuildCx::text`](framebind_core::BuildCx::text) or a
    /// canvas.
    pub fn text_style(self) -> TextStyle {
        TextStyle::new(self.size)
            .with_line_height(self.line_height)
            .with_weight(self.weight)
    }

    /// In dp, before the user's font scale.
    pub(crate) fn line_dp(self) -> f32 {
        self.size * self.line_height
    }
}

/// A named text style of the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TypeRole {
    /// A page's large title. A heading for screen readers.
    Display,
    /// A screen's title. A heading for screen readers.
    Title,
    /// A section's heading. A heading for screen readers.
    Headline,
    /// Running text.
    Body,
    /// Buttons, tabs and other controls.
    Label,
    /// Small supporting text.
    Caption,
    /// A large figure, such as a counter.
    Number,
}

/// One [`TypeStyle`] per [`TypeRole`].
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
    /// A scale from five styles. [`TypeRole::Display`] and [`TypeRole::Number`] take the `title`
    /// style.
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

/// Spacing steps in dp ([`SPACE`]).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Space {
    /// The smallest step.
    pub xs: f32,
    /// The second step.
    pub s: f32,
    /// The middle step, such as a field's top and bottom padding.
    pub m: f32,
    /// The fourth step, such as a card's padding.
    pub l: f32,
    /// The largest step, such as a dialog's padding.
    pub xl: f32,
}

impl Space {
    /// Steps of `xs`, `s`, `m`, `l` and `xl` dp.
    pub const fn new(xs: f32, s: f32, m: f32, l: f32, xl: f32) -> Self {
        Self { xs, s, m, l, xl }
    }
}

/// Corner radii in dp ([`RADIUS`]).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Radius {
    /// Small corners.
    pub s: f32,
    /// Medium corners, such as a field's.
    pub m: f32,
    /// Large corners, such as a card's.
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

/// The spacing steps of the widgets: 4, 8, 12, 16 and 24 dp.
pub const SPACE: Space = Space {
    xs: 4.0,
    s: 8.0,
    m: 12.0,
    l: 16.0,
    xl: 24.0,
};

/// The default look's corner radii at `Density::Touch`: 8, 12 and 16 dp.
pub const RADIUS: Radius = Radius {
    s: 8.0,
    m: 12.0,
    l: 16.0,
    full: 999.0,
};

/// Every token of a theme. Read the current one through a [`ThemeSource`](crate::ThemeSource).
///
/// Changing a `Theme` value changes nothing on the screen unless a [`Look`](crate::Look) returns
/// it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Theme {
    /// One colour per [`ColorRole`].
    pub colors: Colors,
    /// One text style per [`TypeRole`].
    pub type_scale: TypeScale,
    /// The spacing steps ([`SPACE`]).
    pub space: Space,
    /// The corner radii ([`RADIUS`]).
    pub radius: Radius,
    /// The sizes and shapes of the controls.
    pub controls: Controls,
    /// What each [`MaterialRole`](crate::MaterialRole) is made of.
    pub materials: Materials,
    /// The corners, line and shadow of the raised surfaces.
    pub levels: Levels,
}

impl Theme {
    /// A theme from its parts, with [`TOUCH_CONTROLS`], solid [`Materials`] and the light theme's
    /// [`Levels::standard`]. For a dark theme also set `with_levels(Levels::standard(true))`.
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

/// `color` with its alpha multiplied by `alpha` (0 to 1).
pub(crate) fn faded(color: Rgba, alpha: f32) -> Rgba {
    let Rgba(r, g, b, a) = color;
    Rgba(
        r,
        g,
        b,
        (f32::from(a) * alpha.clamp(0.0, 1.0)).round() as u8,
    )
}

/// The default look's theme at `Density::Touch`, for tests and for painters without an element
/// tree. A widget uses [`theme_source`](crate::theme_source), which follows the installed look and
/// the user's settings.
pub fn default_theme(dark: bool) -> Theme {
    soft_theme(LookInput::new(dark, Density::Touch))
}
