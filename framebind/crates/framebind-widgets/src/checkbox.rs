//! The checkbox: a box that is checked, empty or mixed, with a label.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Edges, ElementId, EnabledValue, Role, Semantics, Signal, View, Visual, signal,
};

use crate::TextValue;
use crate::containers::fill_parent;
use crate::focus_ring::focus_ring;
use crate::hover::Hover;
use crate::icon::square;
use crate::icons;
use crate::look::{ThemeSource, theme_source};
use crate::toggle_box::{BoxState, build_label, checkbox_visual, draw_mark, line_layout};

/// The box and its label together.
const DISABLED_OPACITY: f32 = 0.45;

type Reader<T> = Rc<dyn Fn() -> T>;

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

/// A checkbox with its label. A tap anywhere on the line toggles it, and so do Space and Enter.
///
/// It keeps no state: [`Checkbox::toggled`] and [`Checkbox::mixed`] read the app's state, and
/// [`Checkbox::on_change`] writes it. Without `on_change` it is disabled.
///
/// Screen readers get one checkbox with the name `label`: checked, not checked or partly checked.
/// The look sizes the box ([`CheckboxStyle`](crate::CheckboxStyle)).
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
    /// Whether the box is checked. Empty by default.
    pub fn toggled(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.toggled = Rc::new(f);
        self
    }

    /// Whether the box is partly checked, for a box over a set of items. While `f` reads true it
    /// shows a minus, whatever [`Checkbox::toggled`] reads.
    pub fn mixed(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.mixed = Rc::new(f);
        self
    }

    /// Called with the new value on a tap, a screen reader's click, Enter or Space. A mixed box
    /// changes to `true`.
    pub fn on_change(mut self, f: impl FnMut(bool) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    /// Enabled while `enabled` reads true. A disabled checkbox ignores all input and is drawn at 45
    /// % opacity.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }

    /// Draws the box alone. The label is still its name for screen readers, and the tap area is
    /// still the look's smallest target.
    pub fn box_only(mut self) -> Self {
        self.box_only = true;
        self
    }
}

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

    /// A filled box keeps its fill under the pointer.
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
            let words = build_label(cx, shared.source, &label);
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

/// A checkbox without `on_change` gets no tap handler and so is no focus stop.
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

/// The box with a canvas over it that draws the mark. The canvas reads the state while it paints,
/// and takes no touches.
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
        square(source.get().controls.checkbox.box_size)
    });
    boxed
}

/// The visuals of the box and of the root, which are one element when the box stands alone.
fn bind_root_visual(cx: &mut BuildCx, root: ElementId, boxed: ElementId, shared: &Shared) {
    let box_shared = shared.clone();
    let alone = root == boxed;
    let box_look = move || {
        let theme = box_shared.source.get();
        // Read first: an unusable checkbox shows no press and need not subscribe to it.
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

/// The focus ring, and the opacity of a disabled checkbox.
fn ring(shared: &Shared) -> Visual {
    let theme = shared.source.get();
    let visual = Visual::default().opacity(shared.opacity());
    focus_ring(visual, &theme, theme.colors.surface)
}

/// The box, then the label, on a line of at least the look's smallest target.
fn bind_line_look(cx: &mut BuildCx, root: ElementId, shared: &Shared) {
    let source = shared.source;
    cx.bind_layout(root, move || line_layout(source.get().controls.min_target));
}

/// Extends the tap area of a box that stands alone to the look's smallest target.
fn bind_box_reach(cx: &mut BuildCx, boxed: ElementId, source: ThemeSource) {
    cx.bind_hit_outset(boxed, move || {
        let controls = source.get().controls;
        let reach = ((controls.min_target - controls.checkbox.box_size) / 2.0).max(0.0);
        Edges::all(reach)
    });
}
