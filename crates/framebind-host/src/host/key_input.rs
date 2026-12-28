//! Hardware keys, for a host without key rules of its own.

use std::fmt;

use framebind_core::{App, ElementId, FieldKeyRules, ImeSelection, InputKind, KeyEvent};

use super::HostCore;

/// The state of the field that typing goes to. Two equal values mean that its text, caret and
/// composition did not change in between. `Debug` prints nothing of the text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct TypingField {
    secret: bool,
    /// Belongs to one buffer, so it also tells two fields apart.
    revision: u64,
    selection: ImeSelection,
}

impl TypingField {
    /// The focused field of `app`, for an [`AccentHold`](super::AccentHold), which gets only the
    /// app.
    #[must_use]
    pub fn of(app: &App) -> Option<TypingField> {
        let config = app.input_config().filter(|config| !config.read_only)?;
        let (selection, _) = app.ime_selection()?;
        Some(TypingField {
            // The keyboard's config already has a secret kind for a secret buffer.
            secret: InputKind::holds_secret(config.kind, false),
            revision: app.ime_revision()?,
            selection,
        })
    }

    /// Whether the field shows composing text.
    #[must_use]
    pub const fn is_composing(&self) -> bool {
        self.selection.composing.is_some()
    }

    /// Whether the field holds a secret, masked or revealed.
    #[must_use]
    pub const fn is_secret(&self) -> bool {
        self.secret
    }
}

impl fmt::Debug for TypingField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TypingField")
            .field("secret", &self.secret)
            .finish_non_exhaustive()
    }
}

impl HostCore {
    /// Handles a key press or repeat (`App::key_event`). False leaves the key to the platform.
    pub fn key_event(&mut self, event: KeyEvent) -> bool {
        let handled = self.app.key_event(event);
        self.frame_due |= handled;
        handled
    }

    /// Sets which keys a focused field has on this platform. Call it once at the start.
    pub fn field_key_rules(&mut self, rules: FieldKeyRules) {
        self.app.set_field_key_rules(rules);
    }

    /// The field that typing goes to. `None` if no field is focused or it is read-only.
    pub fn typing_field(&self) -> Option<TypingField> {
        TypingField::of(&self.app)
    }

    /// The element that has the keyboard focus.
    pub fn focused_element(&self) -> Option<ElementId> {
        self.app.focused_element()
    }
}
