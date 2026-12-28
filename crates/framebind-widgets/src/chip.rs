//! The filter chip and the row that holds a few of them.

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, EnabledValue, IconData, Justify,
    LayoutStyle, Rgba, Role, Semantics, Signal, TextStyle, View, Visual, signal,
};

use crate::TextValue;
use crate::button::DISABLED_OPACITY;
use crate::containers::hidden;
use crate::focus_ring::focus_ring;
use crate::hover::{Hover, blended, quiet_hover};
use crate::look::{ThemeSource, theme_source};
use crate::scroll::{ScrollBar, scroll_view};
use crate::theme::{ColorRole, RADIUS, Theme, TypeRole};

/// The most chips a [`chip_row`] shows. It leaves out any past this number: use a menu or a sheet
/// for more filters.
pub const MAX_CHIPS: usize = 12;

/// In dp, at every density.
const ICON_DP: f32 = 16.0;

const ICON_GAP_DP: f32 = 6.0;

/// A chip: see [`chip`].
#[must_use]
pub struct Chip {
    label: Rc<dyn Fn() -> String>,
    icon: Option<IconData>,
    selected: Option<Box<dyn Fn() -> bool>>,
    on_tap: Option<Box<dyn FnMut()>>,
    enabled: Option<EnabledValue>,
}

/// A filter chip: a small capsule that is on or off.
///
/// It keeps no state: [`Chip::selected`] reads the app's state, and [`Chip::on_tap`] writes it.
/// Without `on_tap` it is disabled.
///
/// Screen readers get a button with the name `label`, marked selected or not. In a [`chip_row`] it
/// also has its position in the row.
pub fn chip(label: impl Into<TextValue>) -> Chip {
    Chip {
        label: label.into().into_reader(),
        icon: None,
        selected: None,
        on_tap: None,
        enabled: None,
    }
}

impl Chip {
    /// Draws `icon` before the label.
    pub fn icon(mut self, icon: IconData) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Whether the chip is on.
    pub fn selected(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.selected = Some(Box::new(f));
        self
    }

    /// Called on a tap, a screen reader's click, Enter or Space.
    pub fn on_tap(mut self, f: impl FnMut() + 'static) -> Self {
        self.on_tap = Some(Box::new(f));
        self
    }

    /// Enabled while `enabled` reads true. A disabled chip ignores all input and is no focus stop.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }

    /// `place` is its position and the number of chips when it sits in a row.
    fn build_at(self, cx: &mut BuildCx, place: Option<(usize, usize)>) -> ElementId {
        let Chip {
            label,
            icon,
            selected,
            on_tap,
            enabled,
        } = self;
        let source = theme_source(cx);
        let state = State {
            selected: selected.map_or_else(|| Rc::new(|| false) as Rc<dyn Fn() -> bool>, Rc::from),
            usable: enabled,
            has_tap: on_tap.is_some(),
        };
        let (pressed, hover) = (signal(false), Hover::new());
        let root = cx.element();
        let mut parts = Vec::with_capacity(2);
        if let Some(icon) = icon {
            let (look, state) = (source, state.clone());
            let glyph = cx.icon(icon, ICON_DP, move || label_color(&look.get(), &state));
            cx.bind_semantics(glyph, hidden);
            parts.push(glyph);
        }
        let text = label_text(cx, &label, &state, source);
        parts.push(text);
        cx.set_children(root, &parts);
        bind_layout(cx, root, source);
        bind_visual(cx, root, &state, source, pressed, hover);
        if let Some(value) = enabled {
            cx.bind_enabled(root, value);
        }
        cx.on_press_change(root, move |down| pressed.set(down));
        let shown = state.clone();
        hover.follow_while(cx, root, move || shown.shows_hover());
        if let Some(f) = on_tap {
            cx.on_tap(root, f);
        }
        cx.bind_semantics(root, move || Semantics {
            role: Role::Button,
            label: Some(label()),
            selected: Some((state.selected)()),
            position: place.map(|(position, _)| position),
            set_size: place.map(|(_, count)| count),
            disabled: !state.is_usable(),
            ..Semantics::default()
        });
        cx.bind_semantics(text, hidden);
        root
    }
}

impl View for Chip {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        self.build_at(cx, None)
    }
}

#[derive(Clone)]
struct State {
    selected: Rc<dyn Fn() -> bool>,
    usable: Option<EnabledValue>,
    has_tap: bool,
}

impl State {
    fn is_usable(&self) -> bool {
        self.has_tap && self.usable.is_none_or(EnabledValue::get)
    }

    /// A selected chip keeps its fill under the pointer.
    fn shows_hover(&self) -> bool {
        self.is_usable() && !(self.selected)()
    }
}

fn label_color(theme: &Theme, state: &State) -> Rgba {
    let role = match ((state.selected)(), state.is_usable()) {
        (true, _) => ColorRole::OnChipOn,
        (false, true) => ColorRole::OnSurface,
        (false, false) => ColorRole::OnSurfaceFaint,
    };
    theme.colors.get(role)
}

fn label_text(
    cx: &mut BuildCx,
    label: &Rc<dyn Fn() -> String>,
    state: &State,
    source: ThemeSource,
) -> ElementId {
    let (read, state) = (Rc::clone(label), state.clone());
    cx.text(
        move || read(),
        move || {
            let theme = source.get();
            let label = theme.type_scale.get(TypeRole::Label);
            let style = TextStyle::new(theme.controls.chip.label_size)
                .with_line_height(label.line_height)
                .with_weight(label.weight)
                .with_max_lines(Some(1));
            (style, label_color(&theme, &state))
        },
    )
}

/// The chip is drawn at the look's height and tapped over the look's smallest target.
fn bind_layout(cx: &mut BuildCx, root: ElementId, source: ThemeSource) {
    cx.bind_layout(root, move || {
        let style = source.get().controls.chip;
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            justify: Justify::Center,
            gap: ICON_GAP_DP,
            padding: Edges {
                start: style.padding,
                end: style.padding,
                ..Edges::ZERO
            },
            min_height: Dimension::Dp(style.height),
            shrink: 0.0,
            ..LayoutStyle::default()
        }
    });
    cx.bind_hit_outset(root, move || {
        let controls = source.get().controls;
        let side = ((controls.min_target - controls.chip.height) / 2.0).max(0.0);
        Edges {
            top: side,
            bottom: side,
            ..Edges::ZERO
        }
    });
}

/// A disabled chip shows it in its label. A selected one, whose label keeps its colour, is dimmed
/// as a whole.
fn bind_visual(
    cx: &mut BuildCx,
    root: ElementId,
    state: &State,
    source: ThemeSource,
    pressed: Signal<bool>,
    hover: Hover,
) {
    let state = state.clone();
    cx.bind_visual(root, move || {
        let theme = source.get();
        let (colors, controls) = (theme.colors, theme.controls);
        let chosen = (state.selected)();
        let hover = hover.strength(state.shows_hover());
        let (fill, line) = if chosen {
            (colors.chip_on, colors.chip_on)
        } else if pressed.get() && state.is_usable() {
            (colors.fill_pressed, colors.outline)
        } else {
            let rest = Some(colors.get(controls.chip.fill));
            let lit = quiet_hover(&colors, controls.chip.fill, colors.fill_pressed);
            (blended(rest, lit, hover).unwrap_or(lit), colors.outline)
        };
        let faded = chosen && !state.is_usable();
        let visual = Visual::default()
            .background(fill)
            .border((controls.border_width > 0.0).then_some((controls.border_width, line)))
            .radii([RADIUS.full; 4])
            .opacity(if faded { DISABLED_OPACITY } else { 1.0 });
        focus_ring(visual, &theme, colors.surface)
    });
}

/// A row of chips: see [`chip_row`].
#[must_use]
pub struct ChipRow {
    chips: Vec<Chip>,
    label: Option<Rc<dyn Fn() -> String>>,
}

/// A row of up to [`MAX_CHIPS`] chips that scrolls sideways when they do not fit. It fills the
/// width its parent gives it.
///
/// Screen readers get a group with the name [`ChipRow::label`] and one button per chip. The row is
/// one Tab stop, entered at the selected chip or else at the first. The arrow keys move between
/// chips, and Enter or Space taps one.
pub fn chip_row(chips: impl IntoIterator<Item = Chip>) -> ChipRow {
    ChipRow {
        chips: chips.into_iter().take(MAX_CHIPS).collect(),
        label: None,
    }
}

impl ChipRow {
    /// The name of the row for screen readers, such as "Filter".
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }
}

impl View for ChipRow {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        // A visible bar would cover the lower half of the chips and take their taps.
        scroll_view((Strip(self),))
            .horizontal()
            .fit()
            .scroll_bar(ScrollBar::Never)
            .build(cx)
    }
}

/// The scrolling content of a [`ChipRow`].
struct Strip(ChipRow);

impl View for Strip {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let ChipRow { chips, label } = self.0;
        let source = theme_source(cx);
        let root = cx.element();
        let count = chips.len();
        let kids: Vec<_> = chips
            .into_iter()
            .enumerate()
            .map(|(index, chip)| chip.build_at(cx, Some((index, count))))
            .collect();
        cx.set_children(root, &kids);
        cx.set_focus_group(root, true);
        cx.bind_layout(root, move || {
            let controls = source.get().controls;
            let room = controls.focus_ring_width + controls.focus_ring_offset;
            let reach = ((controls.min_target - controls.chip.height) / 2.0).max(0.0);
            let across = reach.max(room);
            LayoutStyle {
                direction: Direction::Row,
                align_items: Align::Center,
                gap: controls.chip.gap,
                padding: Edges {
                    top: across,
                    bottom: across,
                    start: room,
                    end: room,
                },
                ..LayoutStyle::default()
            }
        });
        let name = label.unwrap_or_else(|| Rc::new(String::new));
        cx.bind_semantics(root, move || Semantics {
            role: Role::Group,
            label: Some(name()),
            ..Semantics::default()
        });
        root
    }
}
