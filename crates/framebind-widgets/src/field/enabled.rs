//! [`TextField::enabled`] and what follows it.

use framebind_core::{EditBuffer, ElementId, EnabledValue, effect, untrack};

use super::{Parts, TextField, edit, read};
use crate::button::DISABLED_OPACITY;

impl TextField {
    /// Enabled while `enabled` reads true.
    ///
    /// A disabled field takes no input and cannot be focused, by a
    /// [`FocusHandle`](framebind_core::FocusHandle) either. When it becomes disabled it gives up
    /// the focus, so the keyboard hides, and a shown secret is masked. It keeps its text and its
    /// [error](TextField::error), is drawn at 38 % opacity, and screen readers read it as disabled.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }
}

/// Tracked. True without a value.
pub(crate) fn is_enabled(enabled: Option<EnabledValue>) -> bool {
    enabled.is_none_or(EnabledValue::get)
}

/// Tracked.
pub(super) fn box_opacity(enabled: Option<EnabledValue>) -> f32 {
    if is_enabled(enabled) {
        1.0
    } else {
        DISABLED_OPACITY
    }
}

/// Keeps the focus off a disabled field and its `eye`, even if app code sets it.
///
/// Collapses the selection when the field becomes disabled. A cut that still waits for the
/// platform's answer ([`framebind_core::clipboard_cut`]) then no longer matches and deletes
/// nothing.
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

fn collapse_selection(b: &mut EditBuffer) {
    let end = b.selection().end;
    b.set_caret(end);
}
