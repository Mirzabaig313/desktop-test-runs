//! The sizes and shapes of controls per look and density: [`Controls`].

use framebind_core::{BuildCx, Edges, ElementId};

use crate::button::MIN_TOUCH_DP;
use crate::control_styles::{
    CheckboxStyle, ChipStyle, DEFAULT_SCROLL_BAR_STYLE, DEFAULT_SIDEBAR_STYLE, ListStyle,
    RadioStyle, ScrollBarStyle, SearchStyle, SidebarStyle, SliderStyle, SwitchStyle,
    TOUCH_CHECKBOX, TOUCH_CHIP, TOUCH_LIST, TOUCH_RADIO, TOUCH_SEARCH, TOUCH_SLIDER, TOUCH_SWITCH,
    TOUCH_TAB_BAR, TOUCH_TOP_BAR, TabBarStyle, TopBarStyle,
};
use crate::look::ThemeSource;
use crate::theme::ColorRole;

/// The shape of a [`button`](crate::button)'s container.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum ButtonShape {
    /// Fully round ends.
    Capsule,
    /// A rectangle with corners of this radius, in dp.
    Rounded(f32),
}

impl ButtonShape {
    /// The corner radius to paint, in dp. A capsule's is larger than any box, and painting limits
    /// it to half the height.
    pub(crate) fn radius(self) -> f32 {
        match self {
            ButtonShape::Capsule => crate::theme::RADIUS.full,
            ButtonShape::Rounded(radius) => radius,
        }
    }
}

/// How an on/off control is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ToggleShape {
    /// A sliding track with a thumb.
    Track,
    /// A small box that holds a mark.
    Checkbox,
}

/// The metrics of a [`segmented`](crate::segmented) control, in dp. The track has the look's button
/// radius, and the thumb that radius less [`SegmentedStyle::thumb_inset`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SegmentedStyle {
    /// The height of the track with its line. Text that does not fit makes it taller.
    pub track_height: f32,
    /// The space between the track's line and the thumb.
    pub thumb_inset: f32,
    /// The space between two segments.
    pub gap: f32,
    /// The space before and after a segment's content.
    pub label_padding: f32,
    /// The line around the track, as its width and colour role. `None` draws none.
    pub track_line: Option<(f32, ColorRole)>,
    /// The weight of the chosen label. `None` changes its colour only.
    pub selected_weight: Option<u16>,
}

impl SegmentedStyle {
    /// A style with these sizes, no track line and no weight for the chosen label.
    pub const fn new(track_height: f32, thumb_inset: f32, gap: f32, label_padding: f32) -> Self {
        Self {
            track_height,
            thumb_inset,
            gap,
            label_padding,
            track_line: None,
            selected_weight: None,
        }
    }

    /// This style with [`SegmentedStyle::track_line`] set.
    #[must_use]
    pub const fn with_track_line(mut self, width: f32, role: ColorRole) -> Self {
        self.track_line = Some((width, role));
        self
    }

    /// This style with [`SegmentedStyle::selected_weight`] set.
    #[must_use]
    pub const fn with_selected_weight(mut self, weight: u16) -> Self {
        self.selected_weight = Some(weight);
        self
    }

    /// The space between the track's edge and a segment.
    pub(crate) fn padding(&self) -> f32 {
        self.thumb_inset + self.track_line.map_or(0.0, |(width, _)| width)
    }

    pub(crate) fn thumb_height(&self) -> f32 {
        (self.track_height - 2.0 * self.padding()).max(0.0)
    }
}

/// The default look's segmented control at `Density::Touch`.
pub const TOUCH_SEGMENTED: SegmentedStyle =
    SegmentedStyle::new(42.0, 3.0, 2.0, 14.0).with_track_line(1.0, ColorRole::Separator);

/// What a look and a density set for the controls, in dp: target sizes, heights, line widths and
/// the metrics of each control. Read it from [`Theme::controls`](crate::Theme::controls).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Controls {
    /// The smallest side of anything tappable.
    pub min_target: f32,
    /// The height of a button, an icon button and a text field. When it is less than `min_target`,
    /// the control is still tapped over `min_target`.
    pub control_height: f32,
    /// The height of a list row.
    pub row_height: f32,
    /// The width of a control's border, or 0 for none. A text field has its own.
    pub border_width: f32,
    /// The width of a divider's line.
    pub separator_width: f32,
    /// The width of the focus ring.
    pub focus_ring_width: f32,
    /// The distance between the focus ring and the control it surrounds.
    pub focus_ring_offset: f32,
    /// Whether the surface shows in a gap between the focus ring and the control.
    pub focus_ring_gap: bool,
    /// The shape of a button's container.
    pub button_shape: ButtonShape,
    /// How an on/off control is drawn.
    pub toggle_shape: ToggleShape,
    /// The fill of a [`ButtonVariant::Tonal`](crate::ButtonVariant::Tonal) button at rest.
    pub tonal_fill: ColorRole,
    /// The accent for text and marks on a quiet or tinted fill: the label of a
    /// [`ButtonVariant::Tonal`](crate::ButtonVariant::Tonal) button and the check of a selected
    /// row.
    pub tinted_ink: ColorRole,
    /// The accent for fills that hold no text: a progress bar, a text field's selection and its
    /// handles.
    pub accent_fill: ColorRole,
    /// The metrics of a [`segmented`](crate::segmented) control.
    pub segmented: SegmentedStyle,
    /// The metrics of a switch.
    pub switch: SwitchStyle,
    /// The metrics of a grouped list's rows and sections.
    pub list: ListStyle,
    /// The metrics of a bottom tab bar.
    pub tab_bar: TabBarStyle,
    /// The metrics of a filter chip.
    pub chip: ChipStyle,
    /// The metrics of a top bar.
    pub top_bar: TopBarStyle,
    /// The shape of a search field.
    pub search: SearchStyle,
    /// The metrics of a checkbox.
    pub checkbox: CheckboxStyle,
    /// The metrics of a radio.
    pub radio: RadioStyle,
    /// The metrics of a slider.
    pub slider: SliderStyle,
    /// The metrics of a sidebar.
    pub sidebar: SidebarStyle,
    /// The metrics of a scroll view's bar.
    pub scroll_bar: ScrollBarStyle,
}

impl Controls {
    /// Controls with these sizes, no focus ring gap, capsule buttons, `Track` toggles, a
    /// `SurfacePressed` tonal fill, `Primary` for both accents, and the default look's `Touch`
    /// metrics for everything else.
    pub const fn new(
        min_target: f32,
        control_height: f32,
        row_height: f32,
        border_width: f32,
        separator_width: f32,
        focus_ring_width: f32,
        focus_ring_offset: f32,
    ) -> Self {
        Self {
            min_target,
            control_height,
            row_height,
            border_width,
            separator_width,
            focus_ring_width,
            focus_ring_offset,
            focus_ring_gap: false,
            button_shape: ButtonShape::Capsule,
            toggle_shape: ToggleShape::Track,
            tonal_fill: ColorRole::SurfacePressed,
            tinted_ink: ColorRole::Primary,
            accent_fill: ColorRole::Primary,
            segmented: TOUCH_SEGMENTED,
            switch: TOUCH_SWITCH,
            list: TOUCH_LIST,
            tab_bar: TOUCH_TAB_BAR,
            chip: TOUCH_CHIP,
            top_bar: TOUCH_TOP_BAR,
            search: TOUCH_SEARCH,
            checkbox: TOUCH_CHECKBOX,
            radio: TOUCH_RADIO,
            slider: TOUCH_SLIDER,
            sidebar: DEFAULT_SIDEBAR_STYLE,
            scroll_bar: DEFAULT_SCROLL_BAR_STYLE,
        }
    }

    /// The height of a bar or an action that draws its whole tap area.
    pub(crate) fn tap_height(&self) -> f32 {
        self.control_height.max(self.min_target)
    }

    /// These controls with [`Controls::focus_ring_gap`] set.
    #[must_use]
    pub const fn with_focus_ring_gap(mut self, gap: bool) -> Self {
        self.focus_ring_gap = gap;
        self
    }

    /// These controls with [`Controls::button_shape`] set.
    #[must_use]
    pub const fn with_button_shape(mut self, shape: ButtonShape) -> Self {
        self.button_shape = shape;
        self
    }

    /// These controls with [`Controls::tonal_fill`] set.
    #[must_use]
    pub const fn with_tonal_fill(mut self, role: ColorRole) -> Self {
        self.tonal_fill = role;
        self
    }

    /// These controls with [`Controls::tinted_ink`] set.
    #[must_use]
    pub const fn with_tinted_ink(mut self, role: ColorRole) -> Self {
        self.tinted_ink = role;
        self
    }

    /// These controls with [`Controls::accent_fill`] set.
    #[must_use]
    pub const fn with_accent_fill(mut self, role: ColorRole) -> Self {
        self.accent_fill = role;
        self
    }

    /// These controls with [`Controls::segmented`] set.
    #[must_use]
    pub const fn with_segmented(mut self, style: SegmentedStyle) -> Self {
        self.segmented = style;
        self
    }

    /// These controls with [`Controls::switch`] set.
    #[must_use]
    pub const fn with_switch(mut self, style: SwitchStyle) -> Self {
        self.switch = style;
        self
    }

    /// These controls with [`Controls::list`] set.
    #[must_use]
    pub const fn with_list(mut self, style: ListStyle) -> Self {
        self.list = style;
        self
    }

    /// These controls with [`Controls::tab_bar`] set.
    #[must_use]
    pub const fn with_tab_bar(mut self, style: TabBarStyle) -> Self {
        self.tab_bar = style;
        self
    }

    /// These controls with [`Controls::chip`] set.
    #[must_use]
    pub const fn with_chip(mut self, style: ChipStyle) -> Self {
        self.chip = style;
        self
    }

    /// These controls with [`Controls::top_bar`] set.
    #[must_use]
    pub const fn with_top_bar(mut self, style: TopBarStyle) -> Self {
        self.top_bar = style;
        self
    }

    /// These controls with [`Controls::search`] set.
    #[must_use]
    pub const fn with_search(mut self, style: SearchStyle) -> Self {
        self.search = style;
        self
    }

    /// These controls with [`Controls::checkbox`] set.
    #[must_use]
    pub const fn with_checkbox(mut self, style: CheckboxStyle) -> Self {
        self.checkbox = style;
        self
    }

    /// These controls with [`Controls::radio`] set.
    #[must_use]
    pub const fn with_radio(mut self, style: RadioStyle) -> Self {
        self.radio = style;
        self
    }

    /// These controls with [`Controls::slider`] set.
    #[must_use]
    pub const fn with_slider(mut self, style: SliderStyle) -> Self {
        self.slider = style;
        self
    }

    /// These controls with [`Controls::sidebar`] set.
    #[must_use]
    pub const fn with_sidebar(mut self, style: SidebarStyle) -> Self {
        self.sidebar = style;
        self
    }

    /// These controls with [`Controls::scroll_bar`] set.
    #[must_use]
    pub const fn with_scroll_bar(mut self, style: ScrollBarStyle) -> Self {
        self.scroll_bar = style;
        self
    }

    /// These controls with [`Controls::toggle_shape`] set.
    #[must_use]
    pub const fn with_toggle_shape(mut self, shape: ToggleShape) -> Self {
        self.toggle_shape = shape;
        self
    }
}

/// Which sides of a control the tap area extends past.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    /// Above and below.
    Vertical,
    /// On every side, for a control as wide as it is tall.
    Square,
}

/// Extends the tap area of `e` from `Controls::control_height` to `Controls::min_target`. The
/// accessibility bounds and the focus ring stay those of the drawn box.
///
/// It reads the look only, not the laid out size, so a control that grew with the font scale keeps
/// the same extension.
pub(crate) fn bind_target_reach(cx: &mut BuildCx, e: ElementId, source: ThemeSource, reach: Reach) {
    cx.bind_hit_outset(e, move || {
        let controls = source.get().controls;
        let side = ((controls.min_target - controls.control_height) / 2.0).max(0.0);
        let sideways = if reach == Reach::Square { side } else { 0.0 };
        Edges {
            top: side,
            bottom: side,
            start: sideways,
            end: sideways,
        }
    });
}

/// The default look's focus ring width and its offset, in dp.
pub(crate) const FOCUS_RING_DP: f32 = 2.0;

/// The default look's controls at `Density::Touch`. The tonal fill is the light theme's. The dark
/// theme sets `Fill`.
pub const TOUCH_CONTROLS: Controls = Controls::new(
    MIN_TOUCH_DP,
    44.0,
    56.0,
    1.0,
    1.0,
    FOCUS_RING_DP,
    FOCUS_RING_DP,
)
.with_focus_ring_gap(true)
.with_button_shape(ButtonShape::Rounded(12.0))
.with_tonal_fill(ColorRole::Surface);
