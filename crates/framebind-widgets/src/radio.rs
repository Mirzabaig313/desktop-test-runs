//! The radio group: a column of radios, at most one of them chosen.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, ElementId, EnabledValue, Memo, Role, Semantics, Signal, View, Visual, memo, signal,
};

use crate::TextValue;
use crate::containers::fill_parent;
use crate::focus_ring::focus_ring;
use crate::hover::Hover;
use crate::icon::square;
use crate::look::{ThemeSource, theme_source};
use crate::toggle_box::{BoxState, build_label, draw_dot, line_layout, radio_visual};

/// The most radios a [`radio_group`] shows. It leaves out any past this number: use a menu or a
/// list for more choices.
pub const MAX_RADIOS: usize = 16;

/// The ring and its label together.
const DISABLED_OPACITY: f32 = 0.45;

type Reader<T> = Rc<dyn Fn() -> T>;

/// Shared by the radios.
type ChangeHandler = Rc<RefCell<Box<dyn FnMut(usize)>>>;

/// A choice of a [`radio_group`]: see [`radio`].
#[derive(Clone)]
#[must_use]
pub struct Radio {
    label: Reader<String>,
    enabled: Option<EnabledValue>,
}

/// One choice of a [`radio_group`]. `label` is the text beside the ring and the name for screen
/// readers.
pub fn radio(label: impl Into<TextValue>) -> Radio {
    Radio {
        label: label.into().into_reader(),
        enabled: None,
    }
}

impl Radio {
    /// Enabled while `enabled` reads true. A disabled radio ignores all input, is skipped by the
    /// keyboard and is drawn at 45 % opacity. The other radios of the group are not affected.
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

/// A column of radios, of which at most one is chosen. A tap anywhere on a radio's row chooses it.
///
/// It keeps no state: [`RadioGroup::selected`] reads the app's choice, and
/// [`RadioGroup::on_change`] writes it. Without `on_change` the radios are disabled.
///
/// Screen readers get a radio group with the name [`RadioGroup::label`], and each radio with its
/// position and whether it is chosen. The group is one Tab stop, entered at the chosen radio or
/// else at the first. The arrow keys move between the radios, and Enter or Space chooses one.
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
    /// The index of the chosen radio. `None`, or an index past the last radio, chooses none.
    pub fn selected(mut self, f: impl Fn() -> Option<usize> + 'static) -> Self {
        self.selected = Rc::new(f);
        self
    }

    /// Called with the index of a radio on a tap, a screen reader's click, Enter or Space. Not
    /// called for the radio that is already chosen.
    pub fn on_change(mut self, f: impl FnMut(usize) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    /// The name of the group for screen readers, such as "Contact by".
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// Enabled while `enabled` reads true. The radios of a disabled group ignore all input and are
    /// drawn at 45 % opacity.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }
}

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
        // One memo for all rows, each of which compares it with its own index.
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

    /// A filled one keeps its fill under the pointer.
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

/// The group's value and the radio's own, as one.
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
    let words = build_label(cx, row.source, &label);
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

/// A radio of a group without `on_change` gets no tap handler and so is no focus stop.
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

/// The ring with a canvas over it that draws the dot. The canvas reads the choice while it paints,
/// and takes no touches.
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
    cx.bind_layout(ring, move || square(source.get().controls.radio.size));
    let shown = row.clone();
    cx.bind_visual(ring, move || {
        let theme = shown.source.get();
        // Read first: an unusable radio shows no press and need not subscribe to it.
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

/// The ring, then the label, on a line of at least the look's smallest target.
fn bind_line_look(cx: &mut BuildCx, line: ElementId, row: &Row) {
    let source = row.source;
    cx.bind_layout(line, move || line_layout(source.get().controls.min_target));
    let row = row.clone();
    cx.bind_visual(line, move || {
        let theme = row.source.get();
        let visual = Visual::default()
            .radii([theme.radius.s; 4])
            .opacity(row.opacity());
        focus_ring(visual, &theme, theme.colors.surface)
    });
}
