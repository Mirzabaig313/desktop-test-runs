//! The button widget.

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, EnabledValue, Justify, LayoutStyle,
    Rgba, Role, Semantics, Signal, View, Visual, signal,
};

use crate::TextValue;
use crate::containers::hidden;
use crate::controls::{Reach, bind_target_reach};
use crate::focus_ring::focus_ring;
use crate::hover::{Hover, blended, half_way, quiet_hover, touched};
use crate::look::{ThemeSource, theme_source};
use crate::material::{MaterialRole, Surface};
use crate::theme::{ColorRole, Colors, SPACE, Theme, TypeRole};

/// The default look's smallest touch target at `Density::Touch`, in dp. A widget takes the
/// installed look's `Controls::min_target` for its own targets, not this constant.
pub const MIN_TOUCH_DP: f32 = 48.0;

/// A disabled button's opacity, for [`Button`] and the icon button.
pub(crate) const DISABLED_OPACITY: f32 = 0.38;

/// How strongly a [`Button`] stands out. More variants may come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ButtonVariant {
    /// Primary color with `OnPrimary` text.
    #[default]
    Filled,
    /// A quiet container with primary text.
    Tonal,
    /// No container, primary text.
    Plain,
    /// A destructive action: a danger fill and border with the `OnDanger` label.
    Danger,
}

impl ButtonVariant {
    /// The fill while resting, pressed or hovered; `None` is transparent. `hover` is the hover
    /// strength, 0 to 1, and a press hides it.
    pub(crate) fn container(self, theme: &Theme, pressed: bool, hover: f32) -> Option<Rgba> {
        if pressed {
            return Some(self.pressed_fill(&theme.colors));
        }
        let rest = self.rest_fill(theme);
        blended(rest, self.hover_fill(theme, rest), hover)
    }

    fn rest_fill(self, theme: &Theme) -> Option<Rgba> {
        let c = &theme.colors;
        match self {
            ButtonVariant::Filled => Some(c.primary_fill),
            ButtonVariant::Tonal => Some(c.get(theme.controls.tonal_fill)),
            ButtonVariant::Plain => None,
            ButtonVariant::Danger => Some(c.danger_fill),
        }
    }

    fn pressed_fill(self, c: &Colors) -> Rgba {
        match self {
            ButtonVariant::Filled => c.primary_pressed,
            ButtonVariant::Tonal => c.outline,
            ButtonVariant::Plain => c.surface_pressed,
            ButtonVariant::Danger => c.danger_pressed,
        }
    }

    /// No colour role holds a filled button's hover fill: it is half way to the pressed fill.
    fn hover_fill(self, theme: &Theme, rest: Option<Rgba>) -> Rgba {
        let c = &theme.colors;
        let pressed = self.pressed_fill(c);
        match self {
            ButtonVariant::Danger => c.danger_hover,
            ButtonVariant::Plain => c.hover,
            ButtonVariant::Tonal => quiet_hover(c, theme.controls.tonal_fill, pressed),
            ButtonVariant::Filled => half_way(rest, pressed),
        }
    }

    /// A tonal or danger button's border.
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

    pub(crate) fn label_color(self, theme: &Theme) -> Rgba {
        let c = &theme.colors;
        match self {
            ButtonVariant::Filled => c.on_primary,
            ButtonVariant::Tonal => c.get(theme.controls.tinted_ink),
            ButtonVariant::Plain => c.primary,
            ButtonVariant::Danger => c.on_danger,
        }
    }
}

/// The colours of a button on a container: see [`Button::on_container`].
#[derive(Clone, Copy)]
pub(crate) struct OnContainer {
    /// The label's colour.
    pub(crate) label: ColorRole,
    /// The pressed fill, shown at half strength on hover; at rest there is none.
    pub(crate) pressed: ColorRole,
    /// The container's fill, which the gap of the focus ring takes.
    pub(crate) container: Container,
}

/// What a container a button sits on is filled with.
#[derive(Clone, Copy)]
pub(crate) enum Container {
    Role(ColorRole),
    /// The look's sheet material: a dialog's card, a menu.
    Sheet,
}

impl Container {
    fn fill(self, theme: &Theme) -> Rgba {
        match self {
            Container::Role(role) => theme.colors.get(role),
            Container::Sheet => theme.materials.sheet.fill(&theme.colors),
        }
    }
}

impl OnContainer {
    /// A plain button on the sheet material (a dialog's or a menu's). It presses to `FillPressed`,
    /// as a sheet drawn in `Fill` would hide `SurfacePressed`.
    pub(crate) const SHEET: OnContainer = OnContainer {
        label: ColorRole::Primary,
        pressed: ColorRole::FillPressed,
        container: Container::Sheet,
    };
}

/// A button: see [`button`].
#[must_use]
pub struct Button {
    label: Rc<dyn Fn() -> String>,
    variant: ButtonVariant,
    on_tap: Option<Box<dyn FnMut()>>,
    selected: Option<Box<dyn Fn() -> bool>>,
    enabled: Option<EnabledValue>,
    /// Replaces the variant's label colour and pressed fill.
    on_container: Option<OnContainer>,
    /// See [`Button::highlighted`].
    highlighted: Option<Box<dyn Fn() -> bool>>,
    floating: bool,
}

/// A button with a label, shaped by the look (`Controls::button_shape`). It shows the pressed
/// colour during a press, the hover colour under a mouse pointer and the focus ring with keyboard
/// focus.
///
/// Accessibility services see a button named by its label. It is disabled to them while it has no
/// [`Button::on_tap`] or its [`enabled`](Button::enabled) value is false. Without `on_tap` it is
/// not dimmed and still shows the pressed colour, but no hover colour, takes no focus and refuses
/// accessibility actions. [`Button::enabled`] dims it and stops it on every path.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::{ButtonVariant, button, row};
///
/// fn app() -> impl View {
///     let saved = signal(false);
///     row((
///         button("Save").on_tap(move || saved.set(true)),
///         button("Undo")
///             .variant(ButtonVariant::Tonal)
///             .enabled(saved)
///             .on_tap(move || saved.set(false)),
///     ))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn button(label: impl Into<TextValue>) -> Button {
    Button {
        label: label.into().into_reader(),
        variant: ButtonVariant::Filled,
        on_tap: None,
        selected: None,
        enabled: None,
        on_container: None,
        highlighted: None,
        floating: false,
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

    /// Tells accessibility services whether this is the chosen button of a set, following `f`. It
    /// changes nothing on screen.
    pub fn selected(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.selected = Some(Box::new(f));
        self
    }

    /// Enables the button while `enabled` reads true, such as a
    /// [`Signal<bool>`](framebind_core::Signal) or a [`Memo<bool>`](framebind_core::Memo). Without
    /// it the button is enabled once it has an [`on_tap`](Button::on_tap).
    ///
    /// While disabled, a touch or an accessibility click runs nothing, no pressed or hover colour
    /// shows, Enter and Space go to the system, Tab skips the button and a screen reader is told it
    /// is disabled. It is drawn at 38 % opacity. A change rebuilds nothing.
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

    /// Floats the button over content, such as a picture: the look's
    /// [`MaterialRole::Floating`](crate::MaterialRole::Floating) with a menu's shadow and an
    /// `OnSurface` label, in place of the [`variant`](Button::variant)'s colours. On glass, such as
    /// a bar or a dialog, use a plain button: glass does not go on glass.
    pub fn floating(mut self) -> Self {
        self.floating = true;
        self
    }

    /// Draws a border in the focus ring colour while `on` reads true, for a menu item: the menu's
    /// field handles the keys and keeps the focus.
    pub(crate) fn highlighted(mut self, on: impl Fn() -> bool + 'static) -> Self {
        self.highlighted = Some(Box::new(on));
        self
    }
}

/// The label: one line of `TypeRole::Label`, in `role`'s colour or else the variant's.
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
                role.map_or_else(|| variant.label_color(&theme), |r| theme.colors.get(r)),
            )
        },
    )
}

/// The tap area reaches the look's smallest target through a hit outset.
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

/// What decides a button's fill.
#[derive(Clone, Copy)]
struct Fill {
    variant: ButtonVariant,
    on_container: Option<OnContainer>,
    pressed: Signal<bool>,
    hover: Hover,
    has_tap: bool,
    enabled: Option<EnabledValue>,
    floating: bool,
}

impl Fill {
    fn is_enabled(&self) -> bool {
        self.enabled.is_none_or(EnabledValue::get)
    }

    fn shows_hover(&self) -> bool {
        self.has_tap && self.is_enabled()
    }

    /// The fill now. Subscribes the running binding to the states it reads.
    fn surface(&self, source: ThemeSource, theme: &Theme) -> Surface {
        let pressed = self.pressed.get();
        let hover = self.hover.strength(self.shows_hover());
        if self.floating {
            return floating_surface(source, theme, pressed, hover);
        }
        Surface::fill(self.color(theme, pressed, hover))
    }

    fn color(&self, theme: &Theme, pressed: bool, hover: f32) -> Option<Rgba> {
        let Some(on) = self.on_container else {
            return self.variant.container(theme, pressed, hover);
        };
        let pressed_fill = theme.colors.get(on.pressed);
        if pressed {
            return Some(pressed_fill);
        }
        blended(None, half_way(None, pressed_fill), hover)
    }
}

/// A floating button's surface; `hover` is the hover strength, 0 to 1.
pub(crate) fn floating_surface(
    source: ThemeSource,
    theme: &Theme,
    pressed: bool,
    hover: f32,
) -> Surface {
    let surface = source.surface(theme, MaterialRole::Floating);
    touched(surface, &theme.colors, pressed, hover)
}

fn bind_button_visual(
    cx: &mut BuildCx,
    root: ElementId,
    source: ThemeSource,
    fill: Fill,
    highlighted: Option<Box<dyn Fn() -> bool>>,
) {
    cx.bind_visual(root, move || {
        let opacity = if fill.is_enabled() {
            1.0
        } else {
            DISABLED_OPACITY
        };
        let theme = source.get();
        let controls = theme.controls;
        let raised = theme.levels.raised;
        let surface = fill.surface(source, &theme);
        let border = if highlighted.as_ref().is_some_and(|on| on()) {
            Some((controls.focus_ring_width, theme.colors.focus))
        } else if fill.floating {
            raised.edge(&theme.colors, surface.border())
        } else {
            fill.variant.border(&theme.colors, controls.border_width)
        };
        let shape = Visual::default()
            .radii([controls.button_shape.radius(); 4])
            .shadow(raised.shadow.filter(|_| fill.floating))
            .opacity(opacity);
        let visual = surface.on(shape, border);
        let under = fill
            .on_container
            .map_or(theme.colors.surface, |on| on.container.fill(&theme));
        focus_ring(visual, &theme, under)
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
            highlighted,
            floating,
        } = self;
        let pressed = signal(false);
        let root = cx.element();
        let ink = on_container.map(|on| on.label);
        let ink = ink.or(floating.then_some(ColorRole::OnSurface));
        let text = label_text(cx, &label, variant, ink, source);
        cx.set_children(root, &[text]);
        bind_button_layout(cx, root, source);
        let has_tap = on_tap.is_some();
        let fill = Fill {
            variant,
            on_container,
            pressed,
            hover: Hover::new(),
            has_tap,
            enabled,
            floating,
        };
        bind_button_visual(cx, root, source, fill, highlighted);
        // `bind_enabled` stops activation in the core. `Semantics::disabled` below takes the button
        // out of the focus order and accessibility actions. Neither does the other's job.
        if let Some(value) = enabled {
            cx.bind_enabled(root, value);
        }
        cx.on_press_change(root, move |down| pressed.set(down));
        fill.hover
            .follow_while(cx, root, move || fill.shows_hover());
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
