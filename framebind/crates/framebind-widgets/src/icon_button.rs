//! The icon button: an icon alone that acts when tapped (a close ×, a menu ⋮).

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, ElementId, EnabledValue, IconData, Justify, LayoutStyle, Role,
    Semantics, View, Visual, signal,
};

use crate::TextValue;
use crate::button::{ButtonVariant, DISABLED_OPACITY};
use crate::containers::hidden;
use crate::controls::{Reach, bind_target_reach};
use crate::icon::ICON_SIZE;
use crate::look::theme_source;
use crate::theme::RADIUS;

/// An icon button: see [`icon_button`].
pub struct IconButton {
    icon: IconData,
    label: Rc<dyn Fn() -> String>,
    variant: ButtonVariant,
    on_tap: Option<Box<dyn FnMut()>>,
    enabled: Option<EnabledValue>,
}

/// A round button showing `icon` (24 dp) in a square as large as `Controls::control_height`
/// (44 dp at `Touch` in the default look), tapped over `Controls::min_target` (48 dp there)
/// through a hit outset. Without a container by default ([`ButtonVariant::Plain`]), with the
/// variant's colours otherwise; the pressed colour shows while the press lasts, and a `Primary`
/// focus ring while it has the keyboard focus.
///
/// It has no text, so `label` names it: to accessibility services it is a button named by the
/// label, and it is disabled while it has no [`IconButton::on_tap`] or its
/// [`enabled`](IconButton::enabled) value is false.
pub fn icon_button(icon: IconData, label: impl Into<TextValue>) -> IconButton {
    IconButton {
        icon,
        label: label.into().reader(),
        variant: ButtonVariant::Plain,
        on_tap: None,
        enabled: None,
    }
}

impl IconButton {
    /// How strongly it stands out; [`ButtonVariant::Plain`] (no container) by default.
    pub fn variant(mut self, v: ButtonVariant) -> Self {
        self.variant = v;
        self
    }

    /// Called when a press ends on the button, a screen reader clicks it, or Enter or Space
    /// activates it, while it is enabled.
    pub fn on_tap(mut self, f: impl FnMut() + 'static) -> Self {
        self.on_tap = Some(Box::new(f));
        self
    }

    /// Enabled while `enabled` (a [`Signal<bool>`](framebind_core::Signal) or a
    /// [`Memo<bool>`](framebind_core::Memo)) reads true. Always enabled without it (given an
    /// [`on_tap`](IconButton::on_tap)).
    ///
    /// As [`Button::enabled`](crate::Button::enabled): the value goes to
    /// [`BuildCx::bind_enabled`], so while it is false a touch neither taps nor shows the
    /// pressed colour, Enter and Space go to the system, and an accessibility click is
    /// refused; the button is dimmed and marked disabled for accessibility services and the
    /// focus order. Changing the value rebuilds nothing.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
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
        } = self;
        let source = theme_source(cx);
        let pressed = signal(false);
        let has_tap = on_tap.is_some();
        let usable = move || has_tap && enabled.is_none_or(EnabledValue::get);
        let root = cx.element();
        let glyph = cx.icon(icon, ICON_SIZE, move || {
            variant.label_color(&source.get().colors)
        });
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
            let colors = theme.colors;
            let opacity = if usable() { 1.0 } else { DISABLED_OPACITY };
            Visual::default()
                .background(variant.container(&colors, theme.controls.tonal_fill, pressed.get()))
                .radii([RADIUS.full; 4])
                .focus_ring(colors.primary)
                .opacity(opacity)
        });
        // The gate stops touch, keyboard and accessibility activation in the core, as
        // `Button`'s does; the semantics below take it out of the focus order.
        if let Some(value) = enabled {
            cx.bind_enabled(root, value);
        }
        cx.on_press_change(root, move |down| {
            // A button with nothing to run shows no press.
            if !down || has_tap {
                pressed.set(down);
            }
        });
        if let Some(f) = on_tap {
            cx.on_tap(root, f);
        }
        cx.bind_semantics(root, move || Semantics {
            role: Role::Button,
            label: Some(label()),
            disabled: !usable(),
            ..Semantics::default()
        });
        // The button's label says what the icon shows.
        cx.bind_semantics(glyph, hidden);
        root
    }
}
