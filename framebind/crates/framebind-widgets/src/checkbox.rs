//! The checkbox: a box that is checked, empty or mixed, with its label on one line.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, EnabledValue, LayoutStyle, Role,
    Semantics, Signal, View, Visual, signal,
};

use crate::TextValue;
use crate::containers::{fill_parent, hidden};
use crate::focus_ring::focus_ring;
use crate::hover::Hover;
use crate::icons;
use crate::look::{ThemeSource, theme_source};
use crate::theme::{SPACE, TypeRole};
use crate::toggle_box::{BoxState, checkbox_visual, draw_mark};

/// A disabled checkbox's opacity, the box and its label together, as a disabled switch's.
const DISABLED_OPACITY: f32 = 0.45;

type Reader<T> = Rc<dyn Fn() -> T>;

/// The app's change handler, shared by the tap and the paths that call it.
type ChangeHandler = Rc<RefCell<Box<dyn FnMut(bool)>>>;

/// A checkbox: see [`checkbox`].
#[must_use]
pub struct Checkbox {
    label: Reader<String>,
    toggled: Reader<bool>,
    mixed: Reader<bool>,
    on_change: Option<Box<dyn FnMut(bool)>>,
    enabled: Option<EnabledValue>,
    box_only: bool,
}

/// A checkbox named `label`: a box, empty or filled with `ControlAccent` and a check in the
/// style's [`mark_role`](crate::CheckboxStyle::mark_role) (`SwitchKnob` by default), and
/// its label beside it in the body type. The box and the label make one line, one target of at
/// least the look's smallest target and one focus stop; a tap anywhere on the line toggles, and
/// the label wraps at a large font scale. [`Checkbox::mixed`] draws a minus in place of the check,
/// for a box over a set of which only some items are checked. The look sizes the box
/// ([`CheckboxStyle`](crate::CheckboxStyle)); the mark appears at once, with no motion.
///
/// It keeps no state of its own: [`Checkbox::toggled`] and [`Checkbox::mixed`] give the state
/// and [`Checkbox::on_change`] is where the app writes the new one. Without `on_change` it is
/// disabled.
///
/// To accessibility services it is one checkbox named by `label`, checked, not checked or
/// partly checked; the label's text is not read a second time. It is a Tab stop, and Space and
/// Enter toggle it.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::checkbox;
///
/// fn app() -> impl View {
///     let agreed = signal(false);
///     checkbox("I have read the terms")
///         .toggled(move || agreed.get())
///         .on_change(move |on| agreed.set(on))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn checkbox(label: impl Into<TextValue>) -> Checkbox {
    Checkbox {
        label: label.into().into_reader(),
        toggled: Rc::new(|| false),
        mixed: Rc::new(|| false),
        on_change: None,
        enabled: None,
        box_only: false,
    }
}

impl Checkbox {
    /// Whether the box is checked, following what `f` reads. Empty without it.
    pub fn toggled(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.toggled = Rc::new(f);
        self
    }

    /// Whether the box is partly checked, following what `f` reads: while it is true the box
    /// shows a minus and services read it as mixed, whatever [`Checkbox::toggled`] reads. Never
    /// mixed without it.
    pub fn mixed(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.mixed = Rc::new(f);
        self
    }

    /// Called with the new value when the checkbox is tapped, clicked by a screen reader, or
    /// activated with Enter or Space: the opposite of [`Checkbox::toggled`], and `true` for a
    /// mixed box.
    pub fn on_change(mut self, f: impl FnMut(bool) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    /// Enabled while `enabled` reads true; always enabled without it, given an
    /// [`on_change`](Checkbox::on_change). As [`Button::enabled`](crate::Button::enabled): while
    /// it is false a touch, Enter and Space and an accessibility click do nothing, and the
    /// checkbox is drawn at 45 % opacity.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }

    /// Draws the box alone; the label stays its name for accessibility services. The box is
    /// tapped over the look's smallest target.
    pub fn box_only(mut self) -> Self {
        self.box_only = true;
        self
    }
}

/// What the box, the mark and the input of one checkbox share.
#[derive(Clone)]
struct Shared {
    toggled: Reader<bool>,
    mixed: Reader<bool>,
    on_change: Option<ChangeHandler>,
    enabled: Option<EnabledValue>,
    source: ThemeSource,
    pressed: Signal<bool>,
    hover: Hover,
}

impl Shared {
    fn is_usable(&self) -> bool {
        self.on_change.is_some() && self.enabled.is_none_or(EnabledValue::get)
    }

    /// Whether the pointer shows on it: a filled one keeps its fill.
    fn shows_hover(&self) -> bool {
        self.is_usable() && !self.is_filled()
    }

    fn opacity(&self) -> f32 {
        if self.is_usable() {
            1.0
        } else {
            DISABLED_OPACITY
        }
    }

    fn is_filled(&self) -> bool {
        (self.toggled)() || (self.mixed)()
    }
}

impl View for Checkbox {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Checkbox {
            label,
            toggled,
            mixed,
            on_change,
            enabled,
            box_only,
        } = self;
        let shared = Shared {
            toggled,
            mixed,
            on_change: on_change.map(|f| Rc::new(RefCell::new(f))),
            enabled,
            source: theme_source(cx),
            pressed: signal(false),
            hover: Hover::new(),
        };
        let boxed = build_box(cx, &shared);
        let root = if box_only {
            bind_box_reach(cx, boxed, shared.source);
            boxed
        } else {
            let root = cx.element();
            let words = build_label(cx, &shared, &label);
            cx.set_children(root, &[boxed, words]);
            bind_line_look(cx, root, &shared);
            root
        };
        bind_root_visual(cx, root, boxed, &shared);
        wire_input(cx, root, &shared);
        let usable = shared.clone();
        cx.bind_semantics(root, move || Semantics {
            role: Role::Checkbox,
            label: Some(label()),
            toggled: Some((usable.toggled)()),
            mixed: (usable.mixed)(),
            disabled: !usable.is_usable(),
            ..Semantics::default()
        });
        root
    }
}

/// The tap that toggles `e` (to checked from mixed), its press and hover states, and the gate of
/// the enabled value. A checkbox without an `on_change` has no tap, so it is no focus stop.
fn wire_input(cx: &mut BuildCx, e: ElementId, shared: &Shared) {
    if let Some(value) = shared.enabled {
        cx.bind_enabled(e, value);
    }
    let pressed = shared.pressed;
    cx.on_press_change(e, move |down| pressed.set(down));
    let shown = shared.clone();
    shared
        .hover
        .follow_while(cx, e, move || shown.shows_hover());
    let Some(on_change) = shared.on_change.clone() else {
        return;
    };
    let (toggled, mixed) = (Rc::clone(&shared.toggled), Rc::clone(&shared.mixed));
    cx.on_tap(e, move || {
        let next = mixed() || !toggled();
        (on_change.borrow_mut())(next);
    });
}

/// The box the style sizes, and the canvas over it that draws the check or the minus. The
/// canvas only draws (its box must not take touches) and reads the state in its paint, so a
/// toggle or a look change rebuilds nothing.
fn build_box(cx: &mut BuildCx, shared: &Shared) -> ElementId {
    let boxed = cx.element();
    let (source, toggled, mixed) = (
        shared.source,
        Rc::clone(&shared.toggled),
        Rc::clone(&shared.mixed),
    );
    let mark = cx.canvas(fill_parent(), move |p| {
        let theme = source.get();
        let inset = theme.controls.checkbox.mark_inset;
        if mixed() {
            draw_mark(p, &theme, icons::MINUS, inset);
        } else if toggled() {
            draw_mark(p, &theme, icons::CHECK, inset);
        }
    });
    cx.set_pass_through(mark, true);
    cx.set_children(boxed, &[mark]);
    cx.bind_layout(boxed, move || {
        let side = source.get().controls.checkbox.box_size;
        LayoutStyle {
            width: Dimension::Dp(side),
            height: Dimension::Dp(side),
            shrink: 0.0,
            ..LayoutStyle::default()
        }
    });
    boxed
}

/// The box's look, and the root's focus ring and opacity. The root is the line, or the box when
/// it stands alone, so the box's visual and the root's are one when `root` is `boxed`.
fn bind_root_visual(cx: &mut BuildCx, root: ElementId, boxed: ElementId, shared: &Shared) {
    let box_shared = shared.clone();
    let alone = root == boxed;
    let box_look = move || {
        let theme = box_shared.source.get();
        // A checkbox that takes no input shows neither a press nor a hover: `bind_enabled`
        // stops neither for a checkbox without `on_change`, nor hover at all. Read first, so
        // a press does not add a dependency to the binding.
        let usable = box_shared.is_usable();
        let state = BoxState {
            filled: box_shared.is_filled(),
            pressed: usable && box_shared.pressed.get(),
            hover: box_shared.hover.strength(box_shared.shows_hover()),
        };
        let visual = if alone {
            ring(&box_shared)
        } else {
            Visual::default()
        };
        checkbox_visual(visual, &theme.colors, &theme.controls.checkbox, state)
    };
    cx.bind_visual(boxed, box_look);
    if alone {
        return;
    }
    let shared = shared.clone();
    cx.bind_visual(root, move || {
        let radius = shared.source.get().radius.s;
        ring(&shared).radii([radius; 4])
    });
}

/// The look's focus ring and the opacity of a disabled checkbox.
fn ring(shared: &Shared) -> Visual {
    let theme = shared.source.get();
    let visual = Visual::default().opacity(shared.opacity());
    focus_ring(visual, &theme, theme.colors.surface)
}

/// The line's layout: the box, then the label, centred on a line at least as tall and as wide as
/// the look's smallest target, which grows with the label's text.
fn bind_line_look(cx: &mut BuildCx, root: ElementId, shared: &Shared) {
    let source = shared.source;
    cx.bind_layout(root, move || {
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
}

/// The label in the body type and the text colour, taking what the box leaves, so it wraps.
/// Hidden: the checkbox's node says it.
fn build_label(cx: &mut BuildCx, shared: &Shared, label: &Reader<String>) -> ElementId {
    let (source, read) = (shared.source, Rc::clone(label));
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

/// The tap area of a box alone: it reaches the look's smallest target through a hit outset. The
/// accessibility bounds and the ring stay the drawn box.
fn bind_box_reach(cx: &mut BuildCx, boxed: ElementId, source: ThemeSource) {
    cx.bind_hit_outset(boxed, move || {
        let controls = source.get().controls;
        let reach = ((controls.min_target - controls.checkbox.box_size) / 2.0).max(0.0);
        Edges {
            top: reach,
            bottom: reach,
            start: reach,
            end: reach,
        }
    });
}
