//! The icon button: an icon that acts when tapped.

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, ElementId, EnabledValue, IconData, Justify, LayoutStyle, Role,
    Semantics, View, Visual, signal,
};

use crate::TextValue;
use crate::button::{ButtonVariant, DISABLED_OPACITY, floating_surface};
use crate::containers::hidden;
use crate::controls::{Reach, bind_target_reach};
use crate::focus_ring::focus_ring;
use crate::hover::Hover;
use crate::icon::{ICON_SIZE, square};
use crate::look::theme_source;
use crate::overlay_warnings::held_by_dialog;
use crate::theme::{RADIUS, TypeRole};

/// An icon button: see [`icon_button`].
#[must_use]
pub struct IconButton {
    icon: IconData,
    label: Rc<dyn Fn() -> String>,
    variant: ButtonVariant,
    on_tap: Option<Box<dyn FnMut()>>,
    enabled: Option<EnabledValue>,
    toggled: Option<Rc<dyn Fn() -> bool>>,
    of_window: bool,
    floating: bool,
}

/// A round button that shows `icon`. It is as large as the look's `Controls::control_height` and is
/// tapped over at least `Controls::min_target` (44 and 48 dp at `Touch` in the default look).
///
/// `label` is its name for screen readers, since it has no text. Without [`IconButton::on_tap`] it
/// is disabled.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::{icon_button, icons};
///
/// /// The label is what a screen reader says.
/// fn app() -> impl View {
///     let starred = signal(false);
///     icon_button(icons::STAR, "Star")
///         .toggled(move || starred.get())
///         .on_tap(move || starred.update(|on| *on = !*on))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn icon_button(icon: IconData, label: impl Into<TextValue>) -> IconButton {
    IconButton {
        icon,
        label: label.into().into_reader(),
        variant: ButtonVariant::Plain,
        on_tap: None,
        enabled: None,
        toggled: None,
        of_window: false,
        floating: false,
    }
}

impl IconButton {
    /// How strongly it stands out. [`ButtonVariant::Plain`], with no container, by default.
    pub fn variant(mut self, v: ButtonVariant) -> Self {
        self.variant = v;
        self
    }

    /// Makes it float over a page's content, as [`Button::floating`](crate::Button::floating) does:
    /// on the look's `Floating` material with a shadow, in place of the variant's colours.
    pub fn floating(mut self) -> Self {
        self.floating = true;
        self
    }

    /// Called on a tap, a screen reader's click, Enter or Space.
    pub fn on_tap(mut self, f: impl FnMut() + 'static) -> Self {
        self.on_tap = Some(Box::new(f));
        self
    }

    /// Enabled while `enabled` reads true. A disabled button ignores all input, is dimmed and is no
    /// focus stop.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }

    /// Makes it a button that switches something on and off. Screen readers read it as pressed
    /// while `f` reads true. Nothing changes on the screen.
    pub fn toggled(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.toggled = Some(Rc::new(f));
        self
    }

    /// Makes it a button of the window itself. Its icon has the look's
    /// [`Icon`](crate::ColorRole::Icon) colour and the height of a label's line. It does nothing
    /// while a dialog of the page beside it shows.
    pub(crate) fn of_window(mut self) -> Self {
        self.of_window = true;
        self
    }
}

impl View for IconButton {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let IconButton {
            icon,
            label,
            variant,
            on_tap,
            enabled,
            toggled,
            of_window,
            floating,
        } = self;
        let source = theme_source(cx);
        let (pressed, hover) = (signal(false), Hover::new());
        let has_tap = on_tap.is_some();
        let usable = move || has_tap && enabled.is_none_or(EnabledValue::get);
        let root = cx.element();
        let glyph = cx.icon(icon, ICON_SIZE, move || {
            let theme = source.get();
            let colors = theme.colors;
            if of_window {
                colors.icon
            } else if floating {
                colors.on_surface
            } else {
                variant.label_color(&theme)
            }
        });
        if of_window {
            cx.bind_layout(glyph, move || {
                square(source.get().type_scale.get(TypeRole::Label).line_dp())
            });
        }
        cx.set_children(root, &[glyph]);
        cx.bind_layout(root, move || {
            let target = source.get().controls.control_height;
            LayoutStyle {
                align_items: Align::Center,
                justify: Justify::Center,
                width: Dimension::Dp(target),
                height: Dimension::Dp(target),
                shrink: 0.0,
                ..LayoutStyle::default()
            }
        });
        bind_target_reach(cx, root, source, Reach::Square);
        cx.bind_visual(root, move || {
            let theme = source.get();
            let usable = usable();
            let opacity = if usable { 1.0 } else { DISABLED_OPACITY };
            let (pressed, hover) = (pressed.get(), hover.strength(usable));
            let round = Visual::default().radii([RADIUS.full; 4]).opacity(opacity);
            let visual = if floating {
                let (surface, raised) = (
                    floating_surface(source, &theme, pressed, hover),
                    theme.levels.raised,
                );
                let edge = raised.edge(&theme.colors, surface.border());
                surface.on(round.shadow(raised.shadow), edge)
            } else {
                let fill = round.background(variant.container(&theme, pressed, hover));
                fill.border(variant.border(&theme.colors, theme.controls.border_width))
            };
            focus_ring(visual, &theme, theme.colors.surface)
        });
        if let Some(value) = enabled {
            cx.bind_enabled(root, value);
        }
        let held = held_by_dialog(cx, root);
        cx.on_press_change(root, move |down| {
            // A button with nothing to run shows no press, nor does one that waits for a dialog.
            if !down || (has_tap && !(of_window && held())) {
                pressed.set(down);
            }
        });
        hover.follow_while(cx, root, usable);
        if let Some(mut f) = on_tap {
            let held = held_by_dialog(cx, root);
            cx.on_tap(root, move || {
                if !(of_window && held()) {
                    f();
                }
            });
        }
        cx.bind_semantics(root, move || Semantics {
            role: Role::Button,
            label: Some(label()),
            disabled: !usable(),
            toggled: toggled.as_ref().map(|read| read()),
            ..Semantics::default()
        });
        cx.bind_semantics(glyph, hidden);
        root
    }
}
