//! The button widget.

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, EnabledValue, Justify, LayoutStyle,
    Rgba, Role, Semantics, Signal, View, Visual, signal,
};

use crate::TextValue;
use crate::containers::hidden;
use crate::controls::{Reach, bind_target_reach};
use crate::look::{ThemeSource, theme_source};
use crate::theme::{ColorRole, Colors, SPACE, TypeRole};

/// The default look's smallest touch target at `Density::Touch`, 48 dp: the smallest one a
/// finger hits reliably (Material's accessibility minimum). A widget reads the installed
/// look's `Controls::min_target` instead, which is 24 dp at `Density::Compact`; a widget in
/// another crate does the same for its own targets.
pub const MIN_TOUCH_DP: f32 = 48.0;

/// A disabled button's opacity, over its container and its content: Material's
/// disabled-content alpha. One value for [`Button`] and the icon button.
pub(crate) const DISABLED_OPACITY: f32 = 0.38;

/// How strongly a [`Button`] stands out. More variants may come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ButtonVariant {
    /// Primary color with `OnPrimary` text.
    #[default]
    Filled,
    /// A quiet container with primary text.
    Tonal,
    /// No container, primary text.
    Plain,
    /// A destructive action: the look's danger fill with a line in its pressed colour, and the
    /// `OnDanger` label.
    Danger,
}

impl ButtonVariant {
    /// Container color while resting or pressed; `None` is transparent.
    pub(crate) fn container(
        self,
        c: &Colors,
        tonal_fill: ColorRole,
        pressed: bool,
    ) -> Option<Rgba> {
        match (self, pressed) {
            (ButtonVariant::Filled, false) => Some(c.primary_fill),
            (ButtonVariant::Filled, true) => Some(c.primary_pressed),
            (ButtonVariant::Tonal, false) => Some(c.get(tonal_fill)),
            (ButtonVariant::Tonal, true) => Some(c.outline),
            (ButtonVariant::Plain, false) => None,
            (ButtonVariant::Plain, true) => Some(c.surface_pressed),
            (ButtonVariant::Danger, false) => Some(c.danger_fill),
            (ButtonVariant::Danger, true) => Some(c.danger_pressed),
        }
    }

    /// The container's line: a tonal button's hairline is the control border in `Outline`, a
    /// danger button's is the same width in its pressed colour; the other variants have none.
    pub(crate) fn border(self, c: &Colors, width: f32) -> Option<(f32, Rgba)> {
        if width <= 0.0 {
            return None;
        }
        match self {
            ButtonVariant::Tonal => Some((width, c.outline)),
            ButtonVariant::Danger => Some((width, c.danger_pressed)),
            ButtonVariant::Filled | ButtonVariant::Plain => None,
        }
    }

    pub(crate) fn label_color(self, c: &Colors) -> Rgba {
        match self {
            ButtonVariant::Filled => c.on_primary,
            ButtonVariant::Tonal | ButtonVariant::Plain => c.primary,
            ButtonVariant::Danger => c.on_danger,
        }
    }
}

/// The colours of a button drawn on a container: see [`Button::on_container`].
#[derive(Clone, Copy)]
pub(crate) struct OnContainer {
    /// The label's colour.
    pub(crate) label: ColorRole,
    /// The fill while pressed; at rest the button has none.
    pub(crate) pressed: ColorRole,
}

/// A button: see [`button`].
pub struct Button {
    label: Rc<dyn Fn() -> String>,
    variant: ButtonVariant,
    on_tap: Option<Box<dyn FnMut()>>,
    selected: Option<Box<dyn Fn() -> bool>>,
    enabled: Option<EnabledValue>,
    /// The label's colour and the pressed fill in place of the variant's: a button on a
    /// container the variant was not made for (a notice's) takes that container's text colour,
    /// and a pressed fill that shows on it.
    on_container: Option<OnContainer>,
}

/// A button with a label, shaped by the look (`Controls::button_shape`). The pressed color shows
/// while the press lasts, and a `Primary` focus ring while it has the keyboard focus.
///
/// To accessibility services it is a button named by its label (its text is not read a
/// second time), and disabled while it has no [`Button::on_tap`] or its
/// [`enabled`](Button::enabled) value is false. A button disabled only by having no `on_tap`
/// looks the same as an enabled one (no dimmed style) and still shows its pressed colour
/// under a finger; it is only left out of the focus order and refuses accessibility actions.
/// [`Button::enabled`] is the switch that dims it and stops it on every path.
pub fn button(label: impl Into<TextValue>) -> Button {
    Button {
        label: label.into().reader(),
        variant: ButtonVariant::Filled,
        on_tap: None,
        selected: None,
        enabled: None,
        on_container: None,
    }
}

impl Button {
    /// How strongly it stands out; [`ButtonVariant::Filled`] by default.
    pub fn variant(mut self, v: ButtonVariant) -> Self {
        self.variant = v;
        self
    }

    /// Called when a press ends on the button.
    pub fn on_tap(mut self, f: impl FnMut() + 'static) -> Self {
        self.on_tap = Some(Box::new(f));
        self
    }

    /// Tells accessibility services whether the button is the chosen one of a set (a theme
    /// in a chooser), following what `f` reads. It changes nothing on screen.
    pub fn selected(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.selected = Some(Box::new(f));
        self
    }

    /// Enabled while `enabled` reads true (a [`Signal<bool>`](framebind_core::Signal) the app
    /// writes, or a [`Memo<bool>`](framebind_core::Memo) derived from others, such as "both
    /// fields are filled in and no request is running"); always enabled without it, given an
    /// [`on_tap`](Button::on_tap).
    ///
    /// While disabled it runs nothing on any path: a touch neither taps it nor shows the
    /// pressed colour, Enter and Space on it go to the system, and an accessibility click is
    /// refused. Tab skips it, and a screen reader is told it is disabled. It is drawn at
    /// 38 % opacity (container and label, in the theme's colours, so it follows dark mode).
    /// Changing the value rebuilds nothing.
    ///
    /// The button sets both halves itself: it hands the value to
    /// [`BuildCx::bind_enabled`], which stops touch, keyboard and accessibility activation
    /// in the core, and marks itself [`Semantics::disabled`], which takes it out of the focus
    /// order and the accessibility actions. Neither does the other's job.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }

    /// Draws the label and the pressed fill in `colors` instead of the variant's, for a
    /// [`ButtonVariant::Plain`] button on a container of its own.
    pub(crate) fn on_container(mut self, colors: OnContainer) -> Self {
        self.on_container = Some(colors);
        self
    }
}

/// The button's label: one line in `TypeRole::Label`, in `role`'s colour or, without one, the
/// variant's label colour.
fn label_text(
    cx: &mut BuildCx,
    label: &Rc<dyn Fn() -> String>,
    variant: ButtonVariant,
    role: Option<ColorRole>,
    source: ThemeSource,
) -> ElementId {
    let read = Rc::clone(label);
    cx.text(
        move || read(),
        move || {
            let theme = source.get();
            let style = theme.type_scale.get(TypeRole::Label);
            (
                style.text_style().with_max_lines(Some(1)),
                role.map_or_else(
                    || variant.label_color(&theme.colors),
                    |r| theme.colors.get(r),
                ),
            )
        },
    )
}

/// The button's layout: its label centred in a row as tall as the look's control height; the
/// tap area reaches the look's smallest target through a hit outset.
fn bind_button_layout(cx: &mut BuildCx, root: ElementId, source: ThemeSource) {
    cx.bind_layout(root, move || {
        let controls = source.get().controls;
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            justify: Justify::Center,
            padding: Edges {
                start: SPACE.l,
                end: SPACE.l,
                ..Edges::ZERO
            },
            min_height: Dimension::Dp(controls.control_height),
            ..LayoutStyle::default()
        }
    });
    bind_target_reach(cx, root, source, Reach::Vertical);
}

/// The button's look: the variant's container (pressed or not; `on_container`'s pressed fill
/// while pressed when it is given), the look's button shape, a `Primary` focus ring, and
/// [`DISABLED_OPACITY`] while `enabled` reads false.
fn bind_button_visual(
    cx: &mut BuildCx,
    root: ElementId,
    variant: ButtonVariant,
    on_container: Option<OnContainer>,
    pressed: Signal<bool>,
    enabled: Option<EnabledValue>,
) {
    let source = theme_source(cx);
    cx.bind_visual(root, move || {
        let opacity = if enabled.is_none_or(EnabledValue::get) {
            1.0
        } else {
            DISABLED_OPACITY
        };
        let theme = source.get();
        let controls = theme.controls;
        let border = variant.border(&theme.colors, controls.border_width);
        Visual::default()
            .background(match (on_container, pressed.get()) {
                (Some(on), true) => Some(theme.colors.get(on.pressed)),
                _ => variant.container(&theme.colors, controls.tonal_fill, pressed.get()),
            })
            .border(border)
            .radii([controls.button_shape.radius(); 4])
            .focus_ring(theme.colors.primary)
            .opacity(opacity)
    });
}

impl View for Button {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let source = theme_source(cx);
        let Button {
            label,
            variant,
            on_tap,
            selected,
            enabled,
            on_container,
        } = self;
        let pressed = signal(false);
        let root = cx.element();
        let text = label_text(cx, &label, variant, on_container.map(|on| on.label), source);
        cx.set_children(root, &[text]);
        bind_button_layout(cx, root, source);
        bind_button_visual(cx, root, variant, on_container, pressed, enabled);
        // The gate stops touch, keyboard and accessibility activation in the core; the
        // semantics below take the button out of the focus order and the accessibility
        // actions. Both follow `enabled`, on purpose separately (see `Button::enabled`).
        if let Some(value) = enabled {
            cx.bind_enabled(root, value);
        }
        cx.on_press_change(root, move |down| pressed.set(down));
        let has_tap = on_tap.is_some();
        if let Some(f) = on_tap {
            cx.on_tap(root, f);
        }
        cx.bind_semantics(root, move || Semantics {
            role: Role::Button,
            label: Some(label()),
            disabled: !has_tap || !enabled.is_none_or(EnabledValue::get),
            selected: selected.as_ref().map(|f| f()),
            ..Semantics::default()
        });
        // The button's label already says it.
        cx.bind_semantics(text, hidden);
        root
    }
}
