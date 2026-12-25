//! Keys of a hardware keyboard, for a host that keeps no key rule of its own, and what such a
//! host reads of the field they go to.

use std::fmt;

use framebind_core::{App, ElementId, FieldKeyRules, ImeSelection, InputKind, KeyEvent};

use super::HostCore;

/// The field that typing goes to, as it is at one moment. Two that are equal say that nothing
/// happened to it in between: the same field, the same text, the caret and the composing text
/// where they were.
///
/// Its `Debug` prints whether the field is a secret and nothing of its text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct TypingField {
    secret: bool,
    /// A revision belongs to one buffer, so it also tells two fields apart.
    revision: u64,
    selection: ImeSelection,
}

impl TypingField {
    /// The field of `app`, as [`HostCore::typing_field`] gives it, for an
    /// [`AccentHold`](super::AccentHold), which gets the app alone.
    #[must_use]
    pub fn of(app: &App) -> Option<TypingField> {
        let config = app.input_config().filter(|config| !config.read_only)?;
        let (selection, _) = app.ime_selection()?;
        Some(TypingField {
            // The config the keyboard is told, where a secret buffer is a secret kind already.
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

    /// Whether the field holds a secret, masked or revealed (`InputKind::holds_secret`).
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
    /// One key press or repeat (`App::key_event`). Returns true when the app took it, and then a
    /// frame is wanted; false leaves the key to the platform.
    pub fn key_event(&mut self, event: KeyEvent) -> bool {
        let handled = self.app.key_event(event);
        self.frame_due |= handled;
        handled
    }

    /// Which keys a focused field has on this platform (`App::set_field_key_rules`). Called once
    /// at start.
    pub fn field_key_rules(&mut self, rules: FieldKeyRules) {
        self.app.set_field_key_rules(rules);
    }

    /// The field that typing goes to, or `None` when no field has the focus or the one that has
    /// is read-only. No heap operation.
    pub fn typing_field(&self) -> Option<TypingField> {
        TypingField::of(&self.app)
    }

    /// The element that has the keyboard focus (`App::focused_element`): what a held key's repeat
    /// compares with the focus at the press. No heap operation.
    pub fn focused_element(&self) -> Option<ElementId> {
        self.app.focused_element()
    }
}
