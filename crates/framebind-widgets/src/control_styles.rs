//! The metrics of the controls, in dp. A look sets one of each per density in
//! [`Controls`](crate::Controls). The `TOUCH_*` constants are the default look's values.

use framebind_core::{Rgba, ShadowStyle};

use crate::theme::ColorRole;

/// The metrics of a switch, in dp: a track with a knob inside.
///
/// A look that draws a checkbox in place of a switch (`ToggleShape::Checkbox`) gives the box's size
/// in `track_width` and `track_height`. The other fields are then not read.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SwitchStyle {
    /// The width of the track.
    pub track_width: f32,
    /// The height of the track.
    pub track_height: f32,
    /// The width of the knob at rest.
    pub knob_width: f32,
    /// The space between the track and the knob.
    pub knob_inset: f32,
    /// How much wider the knob grows while it is pressed; 0 for none.
    pub press_widen: f32,
    /// The shadow under the knob.
    pub knob_shadow: ShadowStyle,
    /// The colour role of the knob while the switch is on. While it is off the knob is always
    /// `SwitchKnob`.
    pub on_knob_role: ColorRole,
}

impl SwitchStyle {
    /// A style with these sizes and this shadow, and a `SwitchKnob` knob in both states.
    pub const fn new(
        track_width: f32,
        track_height: f32,
        knob_width: f32,
        knob_inset: f32,
        press_widen: f32,
        knob_shadow: ShadowStyle,
    ) -> Self {
        Self {
            track_width,
            track_height,
            knob_width,
            knob_inset,
            press_widen,
            knob_shadow,
            on_knob_role: ColorRole::SwitchKnob,
        }
    }

    /// This style with [`SwitchStyle::on_knob_role`] set.
    #[must_use]
    pub const fn with_on_knob_role(mut self, role: ColorRole) -> Self {
        self.on_knob_role = role;
        self
    }
}

/// The metrics of a grouped list's rows and sections, in dp.
///
/// A separator starts at the row's text when the row has a leading slot, and
/// [`ListStyle::separator_inset`] from the row's edge when it has none.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ListStyle {
    /// The height of a row with one line of text.
    pub one_line_height: f32,
    /// The height of a row with a title and a subtitle.
    pub two_line_height: f32,
    /// The space at the start and the end of a row.
    pub row_padding: f32,
    /// The side of an icon tile.
    pub leading_size: f32,
    /// The side of an avatar.
    pub avatar_size: f32,
    /// How far a separator is inset from the start of a row that has no leading slot.
    pub separator_inset: f32,
    /// The space above a section's label, between it and the group above.
    pub section_gap: f32,
    /// The space between a leading slot and the text.
    pub leading_gap: f32,
    /// The corner radius of an icon tile.
    pub tile_radius: f32,
    /// The line around an icon tile, as its width and colour role. `None` draws none.
    pub tile_line: Option<(f32, ColorRole)>,
}

impl ListStyle {
    /// A style with these sizes, a 12 dp gap after a leading slot, and tiles of radius 9 with no
    /// line.
    pub const fn new(
        one_line_height: f32,
        two_line_height: f32,
        row_padding: f32,
        leading_size: f32,
        avatar_size: f32,
        separator_inset: f32,
        section_gap: f32,
    ) -> Self {
        Self {
            one_line_height,
            two_line_height,
            row_padding,
            leading_size,
            avatar_size,
            separator_inset,
            section_gap,
            leading_gap: 12.0,
            tile_radius: 9.0,
            tile_line: None,
        }
    }

    /// This style with [`ListStyle::leading_gap`] set.
    #[must_use]
    pub const fn with_leading_gap(mut self, gap: f32) -> Self {
        self.leading_gap = gap;
        self
    }

    /// This style with [`ListStyle::tile_radius`] and [`ListStyle::tile_line`] set.
    #[must_use]
    pub const fn with_tile(mut self, radius: f32, line: Option<(f32, ColorRole)>) -> Self {
        self.tile_radius = radius;
        self.tile_line = line;
        self
    }
}

/// The metrics of a bottom tab bar, in dp. An item is an icon over a label, and the chosen item
/// shows a pill.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TabBarStyle {
    /// The height of the bar.
    pub height: f32,
    /// The width of an item. 0 shares the bar's width equally between the items.
    pub item_width: f32,
    /// The width of the chosen item's pill. 0 is the item's width.
    pub pill_width: f32,
    /// The height of the chosen item's pill. Its ends are round.
    pub pill_height: f32,
    /// The side of an item's icon.
    pub icon_size: f32,
    /// The space between the bar and the screen's bottom edge.
    pub bottom_inset: f32,
    /// The least space between the bar and the screen's sides. 0 attaches the bar to the bottom
    /// edge. Any other value makes a centred, floating capsule, at most 480 dp wide with 90 dp per
    /// tab (times the text scale when that is above 1).
    pub side_inset: f32,
    /// The colour role of the chosen item's pill.
    pub pill_role: ColorRole,
    /// Whether the pill holds the label as well as the icon. Otherwise the label is below it.
    pub label_in_pill: bool,
    /// The font size of an item's label, before the user's font scale.
    pub label_size: f32,
    /// The font weight of an item's label.
    pub label_weight: u16,
}

impl TabBarStyle {
    /// A style with these sizes, an `AccentTint` pill behind the icon only, and labels of 12 dp at
    /// weight 500.
    pub const fn new(
        height: f32,
        item_width: f32,
        pill_width: f32,
        pill_height: f32,
        icon_size: f32,
        bottom_inset: f32,
        side_inset: f32,
    ) -> Self {
        Self {
            height,
            item_width,
            pill_width,
            pill_height,
            icon_size,
            bottom_inset,
            side_inset,
            pill_role: ColorRole::AccentTint,
            label_in_pill: false,
            label_size: 12.0,
            label_weight: 500,
        }
    }

    /// This style with [`TabBarStyle::pill_role`] set.
    #[must_use]
    pub const fn with_pill_role(mut self, role: ColorRole) -> Self {
        self.pill_role = role;
        self
    }

    /// This style with the label inside the pill.
    #[must_use]
    pub const fn with_label_in_pill(mut self) -> Self {
        self.label_in_pill = true;
        self
    }

    /// This style with [`TabBarStyle::label_size`] and [`TabBarStyle::label_weight`] set.
    #[must_use]
    pub const fn with_label(mut self, size: f32, weight: u16) -> Self {
        self.label_size = size;
        self.label_weight = weight;
        self
    }
}

/// The metrics of a filter chip, in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ChipStyle {
    /// The height of the chip.
    pub height: f32,
    /// The space before and after the content.
    pub padding: f32,
    /// The space between two chips.
    pub gap: f32,
    /// The font size of the label, before the user's font scale.
    pub label_size: f32,
    /// The colour role of an unchosen chip's fill.
    pub fill: ColorRole,
}

impl ChipStyle {
    /// A style with these sizes and a `Surface` fill.
    pub const fn new(height: f32, padding: f32, gap: f32, label_size: f32) -> Self {
        Self {
            height,
            padding,
            gap,
            label_size,
            fill: ColorRole::Surface,
        }
    }

    /// This style with [`ChipStyle::fill`] set.
    #[must_use]
    pub const fn with_fill(mut self, role: ColorRole) -> Self {
        self.fill = role;
        self
    }
}

/// The metrics of a top bar, in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TopBarStyle {
    /// The height of the bar.
    pub height: f32,
    /// The height of the bar while its title is large.
    pub large_height: f32,
    /// The side of an icon button's drawn box.
    pub button_size: f32,
    /// The space between the screen's edge and the title.
    pub title_inset: f32,
}

impl TopBarStyle {
    /// A style with these sizes.
    pub const fn new(height: f32, large_height: f32, button_size: f32, title_inset: f32) -> Self {
        Self {
            height,
            large_height,
            button_size,
            title_inset,
        }
    }
}

/// The shape of a search field. Its sizes and radius are a text field's.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SearchStyle {
    /// Whether the field's ends are fully round. Otherwise it has the text field's radius.
    pub capsule: bool,
    /// The colour role of the field's fill.
    pub fill: ColorRole,
    /// The colour role of the field's 1 dp border. `None` draws none.
    pub border: Option<ColorRole>,
}

impl SearchStyle {
    /// A style with this shape, fill and border.
    pub const fn new(capsule: bool, fill: ColorRole, border: Option<ColorRole>) -> Self {
        Self {
            capsule,
            fill,
            border,
        }
    }
}

/// The metrics of a checkbox, in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CheckboxStyle {
    /// The side of the box.
    pub box_size: f32,
    /// The corner radius of the box.
    pub radius: f32,
    /// The width of the border of a box that is off.
    pub line_width: f32,
    /// The space between the box's edge and the square its mark is drawn in.
    pub mark_inset: f32,
    /// The colour role of the border of a box that is off.
    pub border_role: ColorRole,
    /// The colour role of the check and the minus. It needs contrast against `ControlAccent`, which
    /// fills a checked box.
    pub mark_role: ColorRole,
}

impl CheckboxStyle {
    /// A style with these sizes, a `FieldBorder` border and a `SwitchKnob` mark.
    pub const fn new(box_size: f32, radius: f32, line_width: f32, mark_inset: f32) -> Self {
        Self {
            box_size,
            radius,
            line_width,
            mark_inset,
            border_role: ColorRole::FieldBorder,
            mark_role: ColorRole::SwitchKnob,
        }
    }

    /// This style with [`CheckboxStyle::border_role`] set.
    #[must_use]
    pub const fn with_border_role(mut self, role: ColorRole) -> Self {
        self.border_role = role;
        self
    }

    /// This style with [`CheckboxStyle::mark_role`] set.
    #[must_use]
    pub const fn with_mark_role(mut self, role: ColorRole) -> Self {
        self.mark_role = role;
        self
    }
}

/// The metrics of a radio, in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RadioStyle {
    /// The diameter of the radio.
    pub size: f32,
    /// The width of the ring.
    pub line_width: f32,
    /// The diameter of the chosen radio's centre dot.
    pub dot_size: f32,
    /// The colour role of the ring of a radio that is off.
    pub border_role: ColorRole,
    /// The colour role of the chosen radio's dot. It needs contrast against `ControlAccent`, which
    /// fills a chosen radio.
    pub mark_role: ColorRole,
}

impl RadioStyle {
    /// A style with these sizes, a `FieldBorder` ring and a `SwitchKnob` dot.
    pub const fn new(size: f32, line_width: f32, dot_size: f32) -> Self {
        Self {
            size,
            line_width,
            dot_size,
            border_role: ColorRole::FieldBorder,
            mark_role: ColorRole::SwitchKnob,
        }
    }

    /// This style with [`RadioStyle::border_role`] set.
    #[must_use]
    pub const fn with_border_role(mut self, role: ColorRole) -> Self {
        self.border_role = role;
        self
    }

    /// This style with [`RadioStyle::mark_role`] set.
    #[must_use]
    pub const fn with_mark_role(mut self, role: ColorRole) -> Self {
        self.mark_role = role;
        self
    }
}

/// The metrics of a slider, in dp: a track with a thumb on it. The track is `ControlAccent` up to
/// the thumb and [`SliderStyle::track_role`] past it.
///
/// A pressed thumb grows by `thumb_pressed_height - thumb_height` in both directions.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SliderStyle {
    /// The height of the track.
    pub track_height: f32,
    /// The height of the thumb at rest.
    pub thumb_height: f32,
    /// The height of the thumb while it is pressed.
    pub thumb_pressed_height: f32,
    /// The width of the thumb at rest. Its ends are round, so a thumb as wide as it is tall is a
    /// disc.
    pub thumb_width: f32,
    /// The height of the slider. 0 is the look's `min_target`.
    pub height: f32,
    /// The colour role of the track past the thumb.
    pub track_role: ColorRole,
    /// The colour role of the thumb.
    pub thumb_role: ColorRole,
    /// The shadow under the thumb. `None` draws none.
    pub thumb_shadow: Option<ShadowStyle>,
}

impl SliderStyle {
    /// A style with these sizes: a disc in `ControlAccent` with no shadow as the thumb, on a
    /// `FillPressed` track, as tall as the look's smallest target.
    pub const fn new(track_height: f32, thumb_height: f32, thumb_pressed_height: f32) -> Self {
        Self {
            track_height,
            thumb_height,
            thumb_pressed_height,
            thumb_width: thumb_height,
            height: 0.0,
            track_role: ColorRole::FillPressed,
            thumb_role: ColorRole::ControlAccent,
            thumb_shadow: None,
        }
    }

    /// This style with [`SliderStyle::thumb_width`] set.
    #[must_use]
    pub const fn with_thumb_width(mut self, width: f32) -> Self {
        self.thumb_width = width;
        self
    }

    /// This style with [`SliderStyle::height`] set.
    #[must_use]
    pub const fn with_height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// This style with [`SliderStyle::track_role`] set.
    #[must_use]
    pub const fn with_track_role(mut self, role: ColorRole) -> Self {
        self.track_role = role;
        self
    }

    /// This style with [`SliderStyle::thumb_role`] and [`SliderStyle::thumb_shadow`] set.
    #[must_use]
    pub const fn with_thumb(mut self, role: ColorRole, shadow: Option<ShadowStyle>) -> Self {
        self.thumb_role = role;
        self.thumb_shadow = shadow;
        self
    }
}

/// The metrics of a [`sidebar`](fn@crate::sidebar), in dp: a pane of rows with the content panel
/// beside it.
///
/// With a [`SidebarStyle::content_inset`] the panel is a raised card on
/// [`Chrome`](ColorRole::Chrome). Without one it is flat, and [`Background`](ColorRole::Background)
/// fills the window.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SidebarStyle {
    /// The width of the pane.
    pub width: f32,
    /// The least height of a row. A row is never shorter than the look's smallest target.
    pub row_height: f32,
    /// The corner radius of a row.
    pub row_radius: f32,
    /// The space between a row and the pane's sides.
    pub row_inset: f32,
    /// The space around the pane.
    pub pane_inset: f32,
    /// The space between a raised content panel and the window's edges, or 0 for a flat one. There
    /// is none at the side of a visible pane.
    pub content_inset: f32,
    /// The corner radius of a raised content panel.
    pub content_radius: f32,
    /// The corner radius of the pane.
    pub pane_radius: f32,
    /// The fill of a row under the pointer: a colour role and its opacity, 0 to 1.
    pub hover: (ColorRole, f32),
    /// Whether the selected row draws the look's [`Levels::lift`](crate::Levels::lift).
    pub selected_lift: bool,
    /// The colour of the focus ring on a row that is not selected. It needs a contrast of 3:1
    /// against the pane. The selected row's ring is in [`ColorRole::OnSidebarSelected`].
    pub focus_role: ColorRole,
}

impl SidebarStyle {
    /// A style with these sizes, square pane corners, a full [`ColorRole::Hover`] fill, no lift on
    /// the selected row and a [`ColorRole::Focus`] ring.
    pub const fn new(
        width: f32,
        row_height: f32,
        row_radius: f32,
        row_inset: f32,
        pane_inset: f32,
        content_inset: f32,
        content_radius: f32,
    ) -> Self {
        Self {
            width,
            row_height,
            row_radius,
            row_inset,
            pane_inset,
            content_inset,
            content_radius,
            pane_radius: 0.0,
            hover: (ColorRole::Hover, 1.0),
            selected_lift: false,
            focus_role: ColorRole::Focus,
        }
    }

    /// The colour behind the content panel. Paint it behind the sidebar too, and the strip that the
    /// safe area keeps clear looks like part of the window.
    pub const fn ground(&self) -> ColorRole {
        if self.is_raised() {
            ColorRole::Chrome
        } else {
            ColorRole::Background
        }
    }

    pub(crate) const fn is_raised(&self) -> bool {
        self.content_inset > 0.0
    }

    /// This style with [`SidebarStyle::pane_radius`] set.
    #[must_use]
    pub const fn with_pane_radius(mut self, radius: f32) -> Self {
        self.pane_radius = radius;
        self
    }

    /// This style with [`SidebarStyle::hover`] set. `share` is 0 to 1.
    #[must_use]
    pub const fn with_hover(mut self, role: ColorRole, share: f32) -> Self {
        self.hover = (role, share);
        self
    }

    /// This style with [`SidebarStyle::selected_lift`] on.
    #[must_use]
    pub const fn with_selected_lift(mut self) -> Self {
        self.selected_lift = true;
        self
    }

    /// This style with [`SidebarStyle::focus_role`] set.
    #[must_use]
    pub const fn with_focus_role(mut self, role: ColorRole) -> Self {
        self.focus_role = role;
        self
    }
}

const KNOB_SHADOW: ShadowStyle = ShadowStyle::new(1.0, 1.0, Rgba(9, 9, 11, 51));

pub(crate) const TOUCH_SWITCH: SwitchStyle =
    SwitchStyle::new(44.0, 26.0, 22.0, 2.0, 4.0, KNOB_SHADOW);

pub(crate) const TOUCH_LIST: ListStyle = ListStyle::new(56.0, 68.0, 16.0, 32.0, 40.0, 16.0, 24.0)
    .with_leading_gap(12.0)
    .with_tile(9.0, Some((1.0, ColorRole::Separator)));

pub(crate) const TOUCH_TAB_BAR: TabBarStyle =
    TabBarStyle::new(80.0, 72.0, 56.0, 30.0, 22.0, 0.0, 0.0);

pub(crate) const TOUCH_CHIP: ChipStyle = ChipStyle::new(32.0, 12.0, 8.0, 14.0);

pub(crate) const TOUCH_TOP_BAR: TopBarStyle = TopBarStyle::new(64.0, 64.0, 40.0, 20.0);

pub(crate) const TOUCH_SEARCH: SearchStyle =
    SearchStyle::new(false, ColorRole::Surface, Some(ColorRole::FieldBorder));

pub(crate) const TOUCH_CHECKBOX: CheckboxStyle = CheckboxStyle::new(20.0, 6.0, 1.5, 2.0);

pub(crate) const TOUCH_RADIO: RadioStyle = RadioStyle::new(20.0, 1.5, 8.0);

pub(crate) const TOUCH_SLIDER: SliderStyle = SliderStyle::new(4.0, 20.0, 24.0);

/// The default look's sidebar at both densities. Its hover fill is a share of
/// [`ColorRole::FillPressed`], since `Hover` is the light pane's own colour.
pub const DEFAULT_SIDEBAR_STYLE: SidebarStyle =
    SidebarStyle::new(236.0, 30.0, 7.0, 8.0, 0.0, 6.0, 8.0)
        .with_hover(ColorRole::FillPressed, 0.55)
        .with_selected_lift();

/// The metrics of a scroll view's bar, in dp: a thumb along the end edge, or along the bottom edge
/// of a horizontal view. [`ScrollBar::Look`](crate::ScrollBar::Look) shows it at `Density::Compact`
/// only.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ScrollBarStyle {
    /// The thumb's size across the axis.
    pub thickness: f32,
    /// The space between the thumb and the viewport's edges, across the axis and at both ends.
    pub inset: f32,
    /// The shortest thumb.
    pub min_thumb: f32,
    /// Whether the bar fades out once the view stops scrolling.
    pub fades: bool,
    /// The colour role of the thumb.
    pub thumb_role: ColorRole,
    /// The colour role of the track behind the thumb. `None` draws none.
    pub track_role: Option<ColorRole>,
}

impl ScrollBarStyle {
    /// A bar with these sizes that fades, with an `OnSurfaceMuted` thumb and no track.
    pub const fn new(thickness: f32, inset: f32, min_thumb: f32) -> Self {
        Self {
            thickness,
            inset,
            min_thumb,
            fades: true,
            thumb_role: ColorRole::OnSurfaceMuted,
            track_role: None,
        }
    }

    /// This style with [`ScrollBarStyle::fades`] set.
    #[must_use]
    pub const fn with_fades(mut self, fades: bool) -> Self {
        self.fades = fades;
        self
    }

    /// This style with [`ScrollBarStyle::thumb_role`] set.
    #[must_use]
    pub const fn with_thumb_role(mut self, role: ColorRole) -> Self {
        self.thumb_role = role;
        self
    }

    /// This style with [`ScrollBarStyle::track_role`] set.
    #[must_use]
    pub const fn with_track_role(mut self, role: ColorRole) -> Self {
        self.track_role = Some(role);
        self
    }
}

/// The default look's scroll bar at both densities.
pub const DEFAULT_SCROLL_BAR_STYLE: ScrollBarStyle = ScrollBarStyle::new(6.0, 3.0, 24.0);
