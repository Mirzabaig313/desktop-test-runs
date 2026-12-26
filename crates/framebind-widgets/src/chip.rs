//! The filter chip: a small capsule that is on or off, and the row that holds a few of them.
//! [`chip`] builds one, [`chip_row`] a group that scrolls sideways when it does not fit.

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, EnabledValue, IconData, LayoutStyle,
    Role, Semantics, View, Visual, signal,
};
use framebind_core::{Rgba, TextStyle};

use crate::TextValue;
use crate::button::DISABLED_OPACITY;
use crate::containers::hidden;
use crate::focus_ring::focus_ring;
use crate::hover::{Hover, blended, quiet_hover};
use crate::look::{ThemeSource, theme_source};
use crate::scroll::{ScrollBar, scroll_view};
use crate::theme::{ColorRole, RADIUS, Theme, TypeRole};

/// The most chips a [`chip_row`] shows. Chips past it are left out: more filters than this
/// belong in a menu or a sheet.
pub const MAX_CHIPS: usize = 12;

/// The side of a chip's icon, in dp. An icon is drawn at the size its caller picks, so it does
/// not follow the density.
const ICON_DP: f32 = 16.0;

/// The space between a chip's icon and its label, in dp.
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

/// A chip named `label`: a capsule of the look's chip height with the label in it, tapped over
/// the look's smallest target through a hit outset. It is a toggle the app owns: [`Chip::selected`]
/// says whether it is on, and [`Chip::on_tap`] is where the app writes the new state. A chip with
/// no `on_tap` is disabled.
///
/// To accessibility services it is a button named by the label and marked selected or not.
/// Chips of one [`chip_row`] also carry their position in the row.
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

    /// Whether the chip is on, following what `f` reads. An unselected chip is drawn on the look's
    /// chip fill with a line; a selected one in the chip-on colours.
    pub fn selected(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.selected = Some(Box::new(f));
        self
    }

    /// Called when a press ends on the chip, a screen reader clicks it, or Enter or Space
    /// activates it, while it is enabled.
    pub fn on_tap(mut self, f: impl FnMut() + 'static) -> Self {
        self.on_tap = Some(Box::new(f));
        self
    }

    /// Enabled while `enabled` reads true; always enabled without it, given an
    /// [`on_tap`](Chip::on_tap). As [`Button::enabled`](crate::Button::enabled): while it is
    /// false a touch, Enter and Space and an accessibility click do nothing, the label is faint,
    /// and the chip is marked disabled for accessibility services and the focus order.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }

    /// Builds the chip; `place` is its position and the row's count when it sits in a row.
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
        let named = label;
        cx.bind_semantics(root, move || Semantics {
            role: Role::Button,
            label: Some(named()),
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

/// What the chip's bindings read.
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

    /// Whether the pointer shows on the chip: a chosen one keeps its fill.
    fn shows_hover(&self) -> bool {
        self.is_usable() && !(self.selected)()
    }
}

/// The label's and the icon's colour: on the chip-on fill while chosen, faint while the chip is
/// not usable, the text colour otherwise.
fn label_color(theme: &Theme, state: &State) -> Rgba {
    let role = match ((state.selected)(), state.is_usable()) {
        (true, _) => ColorRole::OnChipOn,
        (false, true) => ColorRole::OnSurface,
        (false, false) => ColorRole::OnSurfaceFaint,
    };
    theme.colors.get(role)
}

/// The label: one line at the chip's label size in the label type's line height and weight.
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

/// The chip's layout: its content centred in a row as tall as the look's chip height, which
/// never shrinks in a row that is too narrow; the tap area reaches the look's smallest target
/// through a hit outset above and below.
fn bind_layout(cx: &mut BuildCx, root: ElementId, source: ThemeSource) {
    cx.bind_layout(root, move || {
        let style = source.get().controls.chip;
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            justify: framebind_core::Justify::Center,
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

/// The chip's look: the chip-on fill and line while chosen, the look's chip fill with the
/// `Outline` line otherwise, the pressed fill while a press lasts, the hover fill of an
/// unchosen chip under the pointer, the look's focus ring, and [`DISABLED_OPACITY`] for a chosen
/// chip that is not usable (an unchosen one shows it in its label).
fn bind_visual(
    cx: &mut BuildCx,
    root: ElementId,
    state: &State,
    source: ThemeSource,
    pressed: framebind_core::Signal<bool>,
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

/// A row of at most [`MAX_CHIPS`] chips, [`ChipStyle::gap`](crate::ChipStyle::gap) apart, that
/// scrolls sideways when they do not fit. It fills the width its parent gives it. Its height is
/// the chips' target (48 dp at `Touch` in the default look), so a chip's tap area and focus
/// ring stay inside the scrolling view, and it is padded at the sides by the focus ring's room.
///
/// To accessibility services it is a group named by [`ChipRow::label`] holding one button per
/// chip, each with its position in the set. The chips are one Tab stop (a focus group): Tab
/// enters at the chosen chip, or at the first when none is chosen, and leaves in one step. The
/// arrow keys move between the chips and stop at the ends, and Enter or Space chooses the one
/// that has the focus.
pub fn chip_row(chips: impl IntoIterator<Item = Chip>) -> ChipRow {
    ChipRow {
        chips: chips.into_iter().take(MAX_CHIPS).collect(),
        label: None,
    }
}

impl ChipRow {
    /// The name of the whole row for accessibility services ("Filter").
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }
}

impl View for ChipRow {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        // No bar: one that stays would lie over the lower half of the chips and take their taps.
        scroll_view((Strip(self),))
            .horizontal()
            .fit()
            .scroll_bar(ScrollBar::Never)
            .build(cx)
    }
}

/// The scrolling content of a [`ChipRow`]: the chips side by side, as one focus group.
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
