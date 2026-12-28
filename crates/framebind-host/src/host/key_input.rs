//! Hardware keys, for a host without key rules of its own.

use std::fmt;

use framebind_core::{
    App, ElementId, FieldKeyRules, ImeSelection, InputKind, Key, KeyEvent, Modifiers,
};

use super::{BACK_INVOKED, EDGE_NONE, HostCore, NoAccent};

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

    /// [`HostCore::key_event`] for a desktop, which has no Back of its own: a first Escape with no
    /// modifier that the app does not take is Back, while the app can go back and typing goes to
    /// no field. False leaves the key to the platform.
    pub fn key_or_back(&mut self, event: KeyEvent) -> bool {
        // Read first: the app may move the focus while it handles the key.
        let typing = self.typing_field().is_some();
        if self.key_event(event) {
            return true;
        }
        let plain =
            event.key == Key::Escape && event.modifiers == Modifiers::default() && !event.repeat;
        // A dead key waits only in a field, so there is no accent to drop.
        plain
            && !typing
            && self.can_go_back()
            && self.back(BACK_INVOKED, 0.0, EDGE_NONE, &mut NoAccent)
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
