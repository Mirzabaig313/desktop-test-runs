//! The radio group: a column of radios, at most one of them chosen. [`radio_group`] builds it from
//! [`radio`]s.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, ElementId, EnabledValue, LayoutStyle, Memo, Role,
    Semantics, Signal, View, Visual, memo, signal,
};

use crate::TextValue;
use crate::containers::{fill_parent, hidden};
use crate::focus_ring::focus_ring;
use crate::hover::Hover;
use crate::look::{ThemeSource, theme_source};
use crate::theme::{SPACE, TypeRole};
use crate::toggle_box::{BoxState, draw_dot, radio_visual};

/// The most radios a [`radio_group`] shows. Radios past it are left out: more than sixteen
/// choices belong in a menu or a list.
pub const MAX_RADIOS: usize = 16;

/// A disabled radio's opacity, the ring and its label together, as a disabled checkbox's.
const DISABLED_OPACITY: f32 = 0.45;

type Reader<T> = Rc<dyn Fn() -> T>;

/// The app's change handler, shared by the radios.
type ChangeHandler = Rc<RefCell<Box<dyn FnMut(usize)>>>;

/// One choice of a [`radio_group`]: a label, and whether it can be chosen. See [`radio`].
#[derive(Clone)]
#[must_use]
pub struct Radio {
    label: Reader<String>,
    enabled: Option<EnabledValue>,
}

/// A radio named `label`: the text its row shows beside the ring, and what a screen reader says.
pub fn radio(label: impl Into<TextValue>) -> Radio {
    Radio {
        label: label.into().into_reader(),
        enabled: None,
    }
}

impl Radio {
    /// Enabled while `enabled` reads true; always enabled without it, given a group with an
    /// [`on_change`](RadioGroup::on_change). While it is false this radio takes no touch, Enter,
    /// Space or accessibility click, is skipped by Tab and the arrow keys, and is drawn at 45 %
    /// opacity. The other radios of the group are not affected.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }
}

/// A radio group: see [`radio_group`].
#[must_use]
pub struct RadioGroup {
    radios: Vec<Radio>,
    selected: Reader<Option<usize>>,
    on_change: Option<Box<dyn FnMut(usize)>>,
    label: Option<Reader<String>>,
    enabled: Option<EnabledValue>,
}

/// A column of radios with at most one chosen. Each radio is a row of a ring and its label in the
/// body type, at least as tall and as wide as the look's smallest target; a tap anywhere on the
/// row chooses it. At most [`MAX_RADIOS`] are shown. The ring of the chosen radio is filled with
/// `ControlAccent` and has a dot in the style's [`mark_role`](crate::RadioStyle::mark_role)
/// (`SwitchKnob` by default) in its centre, which appears at once, with no motion.
///
/// It keeps no choice of its own: [`RadioGroup::selected`] gives the index and
/// [`RadioGroup::on_change`] is where the app writes a new one. Without `selected`, or with an
/// index past the last radio, none is chosen; without `on_change` the radios are disabled.
///
/// To accessibility services it is a radio group named by [`RadioGroup::label`], with the number
/// of radios, holding one radio per row, each marked chosen or not and with its position in the
/// set; the label's text is not read a second time. The radios are one Tab stop (a focus group):
/// Tab enters at the chosen radio, or at the first when none is chosen, and leaves in one step.
/// The arrow keys move between the radios and stop at the ends, and Enter or Space chooses the
/// one that has the focus.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::{radio, radio_group};
///
/// fn app() -> impl View {
///     let size = signal(None);
///     radio_group([radio("Small"), radio("Medium"), radio("Large")])
///         .label("Size")
///         .selected(move || size.get())
///         .on_change(move |index| size.set(Some(index)))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn radio_group(items: impl IntoIterator<Item = Radio>) -> RadioGroup {
    RadioGroup {
        radios: items.into_iter().take(MAX_RADIOS).collect(),
        selected: Rc::new(|| None),
        on_change: None,
        label: None,
        enabled: None,
    }
}

impl RadioGroup {
    /// The index of the chosen radio, following what `f` reads; `None`, or an index past the last
    /// radio, chooses none.
    pub fn selected(mut self, f: impl Fn() -> Option<usize> + 'static) -> Self {
        self.selected = Rc::new(f);
        self
    }

    /// Called with the index of a radio that is tapped, clicked by a screen reader, or activated
    /// with Enter or Space. It is not called for the chosen radio.
    pub fn on_change(mut self, f: impl FnMut(usize) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    /// The name of the whole group for accessibility services ("Contact by").
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// Enabled while `enabled` reads true; always enabled without it, given an
    /// [`on_change`](RadioGroup::on_change). As [`Button::enabled`](crate::Button::enabled): while
    /// it is false a touch, Enter and Space and an accessibility click do nothing on every radio,
    /// and they are drawn at 45 % opacity.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }
}

/// What every row of one group shares.
struct Group {
    chosen: Memo<Option<usize>>,
    on_change: Option<ChangeHandler>,
    enabled: Option<EnabledValue>,
    source: ThemeSource,
}

impl View for RadioGroup {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let RadioGroup {
            radios,
            selected,
            on_change,
            label,
            enabled,
        } = self;
        // One read of the app's value per change; each row compares it with its own index.
        let group = Group {
            chosen: memo(move || selected()),
            on_change: on_change.map(|f| Rc::new(RefCell::new(f))),
            enabled,
            source: theme_source(cx),
        };
        let count = radios.len();
        let rows: Vec<ElementId> = radios
            .into_iter()
            .enumerate()
            .map(|(index, item)| build_row(cx, &group, index, item))
            .collect();
        let root = cx.element();
        cx.set_children(root, &rows);
        cx.set_focus_group(root, true);
        let name = label.unwrap_or_else(|| Rc::new(String::new));
        cx.bind_semantics(root, move || Semantics {
            role: Role::RadioGroup,
            label: Some(name()),
            set_size: Some(count),
            ..Semantics::default()
        });
        root
    }
}

/// What the ring, the label and the input of one radio share.
#[derive(Clone)]
struct Row {
    chosen: Memo<bool>,
    on_change: Option<ChangeHandler>,
    enabled: Option<EnabledValue>,
    source: ThemeSource,
    pressed: Signal<bool>,
    hover: Hover,
}

impl Row {
    fn is_usable(&self) -> bool {
        self.on_change.is_some() && self.enabled.is_none_or(EnabledValue::get)
    }

    /// Whether the pointer shows on it: a filled one keeps its fill.
    fn shows_hover(&self) -> bool {
        self.is_usable() && !self.chosen.get()
    }

    fn opacity(&self) -> f32 {
        if self.is_usable() {
            1.0
        } else {
            DISABLED_OPACITY
        }
    }
}

/// The enabled value of a radio: its group's and its own together, so one gate covers both.
fn both_enabled(group: Option<EnabledValue>, own: Option<EnabledValue>) -> Option<EnabledValue> {
    match (group, own) {
        (Some(group), Some(own)) => Some(
            memo(move || {
                let (group, own) = (group.get(), own.get());
                group && own
            })
            .into(),
        ),
        (group, own) => group.or(own),
    }
}

/// One radio: its ring and label in a row, the focus ring around the row, and the tap that
/// chooses it.
fn build_row(cx: &mut BuildCx, group: &Group, index: usize, item: Radio) -> ElementId {
    let Radio { label, enabled } = item;
    let current = group.chosen;
    let row = Row {
        chosen: memo(move || current.get() == Some(index)),
        on_change: group.on_change.clone(),
        enabled: both_enabled(group.enabled, enabled),
        source: group.source,
        pressed: signal(false),
        hover: Hover::new(),
    };
    let line = cx.element();
    let ring = build_ring(cx, &row);
    let words = build_label(cx, &row, &label);
    cx.set_children(line, &[ring, words]);
    bind_line_look(cx, line, &row);
    wire_input(cx, line, &row, index);
    let usable = row.clone();
    cx.bind_semantics(line, move || Semantics {
        role: Role::Radio,
        label: Some(label()),
        toggled: Some(usable.chosen.get()),
        position: Some(index),
        disabled: !usable.is_usable(),
        ..Semantics::default()
    });
    line
}

/// The tap that chooses the radio, its press and hover states, and the gate of the enabled
/// value. A radio of a group with no `on_change` has no tap, so it is no focus stop.
fn wire_input(cx: &mut BuildCx, line: ElementId, row: &Row, index: usize) {
    if let Some(value) = row.enabled {
        cx.bind_enabled(line, value);
    }
    let pressed = row.pressed;
    cx.on_press_change(line, move |down| pressed.set(down));
    let shown = row.clone();
    row.hover
        .follow_while(cx, line, move || shown.shows_hover());
    let Some(on_change) = row.on_change.clone() else {
        return;
    };
    let chosen = row.chosen;
    cx.on_tap(line, move || {
        if !chosen.get_untracked() {
            (on_change.borrow_mut())(index);
        }
    });
}

/// The ring the style sizes, and the canvas over it that draws the dot. The canvas only draws
/// (its box must not take touches) and reads the choice in its paint, so a choice or a look
/// change rebuilds nothing.
fn build_ring(cx: &mut BuildCx, row: &Row) -> ElementId {
    let ring = cx.element();
    let (source, chosen) = (row.source, row.chosen);
    let dot = cx.canvas(fill_parent(), move |p| {
        if chosen.get() {
            let theme = source.get();
            draw_dot(p, &theme, theme.controls.radio.dot_size);
        }
    });
    cx.set_pass_through(dot, true);
    cx.set_children(ring, &[dot]);
    cx.bind_layout(ring, move || {
        let side = source.get().controls.radio.size;
        LayoutStyle {
            width: Dimension::Dp(side),
            height: Dimension::Dp(side),
            shrink: 0.0,
            ..LayoutStyle::default()
        }
    });
    let shown = row.clone();
    cx.bind_visual(ring, move || {
        let theme = shown.source.get();
        // A radio that takes no input shows neither a press nor a hover: `bind_enabled` stops
        // neither for a group without `on_change`, nor hover at all. Read first, so a press
        // does not add a dependency to the binding.
        let usable = shown.is_usable();
        let state = BoxState {
            filled: shown.chosen.get(),
            pressed: usable && shown.pressed.get(),
            hover: shown.hover.strength(shown.shows_hover()),
        };
        radio_visual(
            Visual::default(),
            &theme.colors,
            &theme.controls.radio,
            state,
        )
    });
    ring
}

/// The row's layout and look: the ring, then the label, centred on a line at least as tall and as
/// wide as the look's smallest target, which grows with the label's text; the look's focus ring
/// around it, and the opacity of a disabled radio.
fn bind_line_look(cx: &mut BuildCx, line: ElementId, row: &Row) {
    let source = row.source;
    cx.bind_layout(line, move || {
        let target = source.get().controls.min_target;
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            gap: SPACE.s,
            min_height: Dimension::Dp(target),
            min_width: Dimension::Dp(target),
            ..LayoutStyle::default()
        }
    });
    let row = row.clone();
    cx.bind_visual(line, move || {
        let theme = row.source.get();
        let visual = Visual::default()
            .radii([theme.radius.s; 4])
            .opacity(row.opacity());
        focus_ring(visual, &theme, theme.colors.surface)
    });
}

/// The label in the body type and the text colour, taking what the ring leaves, so it wraps.
/// Hidden: the radio's node says it.
fn build_label(cx: &mut BuildCx, row: &Row, label: &Reader<String>) -> ElementId {
    let (source, read) = (row.source, Rc::clone(label));
    let text = cx.text(
        move || read(),
        move || {
            let theme = source.get();
            let style = theme.type_scale.get(TypeRole::Body).text_style();
            (style, theme.colors.on_surface)
        },
    );
    cx.bind_semantics(text, hidden);
    cx.bind_layout(text, || LayoutStyle {
        grow: 1.0,
        shrink: 1.0,
        min_width: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    });
    text
}
