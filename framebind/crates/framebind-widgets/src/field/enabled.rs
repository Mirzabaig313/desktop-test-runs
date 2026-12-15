//! The field's enabled value ([`TextField::enabled`]): what reads it, and the effect that
//! gives up the focus while it is false.

use framebind_core::{EditBuffer, ElementId, EnabledValue, effect, untrack};

use super::{Parts, TextField, edit, read};
use crate::button::DISABLED_OPACITY;

impl TextField {
    /// Enabled while `enabled` reads true (a [`Signal<bool>`](framebind_core::Signal) the app
    /// writes, or a [`Memo<bool>`](framebind_core::Memo) derived from others, such as "no
    /// request is running"); always enabled without it.
    ///
    /// While disabled the field takes no input on any path. It cannot be focused: a tap, a
    /// double tap, a long press and its drag, Tab, an accessibility action and a
    /// [`FocusHandle`](framebind_core::FocusHandle) all leave it alone, and the focus that app
    /// code writes to it is taken back at once. It gives up the focus when it becomes
    /// disabled, so the keyboard hides and a composition ends, and with no focus no key, IME
    /// edit, paste or menu action reaches it. Its handles and selection menu go, and a handle
    /// dragged at that moment moves nothing more. A selection is collapsed to its end when
    /// it becomes disabled, so a cut the platform confirms afterwards deletes nothing. A
    /// screen reader is told it is disabled. A [`secret_field`](crate::secret_field) stays
    /// masked: a shown secret masks again as the focus leaves, and its eye is disabled too.
    ///
    /// It is drawn at 38 % opacity: the box, the text, the placeholder, the eye and the
    /// [error](TextField::error) line together, still in their theme roles, so it follows
    /// dark mode, font scale and bold text. Nothing is cleared: the text and the error stay
    /// until the app changes them. Changing the value rebuilds nothing.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }
}

/// Whether a field following `enabled` is enabled now (tracked): always without a value.
pub(crate) fn is_enabled(enabled: Option<EnabledValue>) -> bool {
    enabled.is_none_or(EnabledValue::get)
}

/// The box's opacity (tracked): [`DISABLED_OPACITY`] while the field is disabled, else 1.
pub(super) fn box_opacity(enabled: Option<EnabledValue>) -> f32 {
    if is_enabled(enabled) {
        1.0
    } else {
        DISABLED_OPACITY
    }
}

/// While the field is disabled, keeps the focus off its box and its `eye`: it gives up the
/// focus when it becomes disabled, and takes back a focus app code writes to it then (the
/// core starts input for any focused text input that is alive). On becoming disabled it also
/// collapses a selection to its end, so a cut still waiting for the platform's confirmation
/// ([`framebind_core::clipboard_cut`]) no longer matches and deletes nothing. Nothing for a
/// field without an enabled value.
pub(super) fn give_up_focus_while_disabled(p: Parts, eye: Option<ElementId>) {
    let Parts {
        field,
        buffer,
        focus,
        enabled,
        ..
    } = p;
    let Some(enabled) = enabled else {
        return;
    };
    let mut was_enabled = true;
    effect(move || {
        let on = enabled.get();
        let now = focus.get();
        if !on && now.is_some() && (now == Some(field) || now == eye) {
            focus.set(None);
        }
        if was_enabled && !on && untrack(|| read(buffer, |b| !b.selection().is_empty())) {
            edit(buffer, collapse_selection);
        }
        was_enabled = on;
    });
}

/// Collapses the selection to its end.
fn collapse_selection(b: &mut EditBuffer) {
    let end = b.selection().end;
    b.set_caret(end);
}
