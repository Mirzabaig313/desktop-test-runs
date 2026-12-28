//! The keys of a focused field that differ between platforms.

/// The keys of a focused field that only some platforms have. The host sets them at start with
/// [`App::set_field_key_rules`](crate::App::set_field_key_rules).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FieldKeyRules {
    /// Shift+Insert pastes, Ctrl+Insert copies and Shift+Delete cuts. When false, a field ignores
    /// Insert, and Shift+Delete deletes after the caret.
    pub clipboard_keys: bool,
    /// A character with Alt held is a [shortcut](crate::BuildCx::on_shortcut) and not text. When
    /// false it is typed, as with Option on a Mac. A character made with AltGr arrives without Alt
    /// and is always text.
    pub alt_shortcuts: bool,
}

impl FieldKeyRules {
    /// Both rules off.
    #[must_use]
    pub const fn new() -> FieldKeyRules {
        FieldKeyRules {
            clipboard_keys: false,
            alt_shortcuts: false,
        }
    }

    /// Sets [`FieldKeyRules::clipboard_keys`].
    #[must_use]
    pub const fn with_clipboard_keys(self, clipboard_keys: bool) -> FieldKeyRules {
        FieldKeyRules {
            clipboard_keys,
            ..self
        }
    }

    /// Sets [`FieldKeyRules::alt_shortcuts`].
    #[must_use]
    pub const fn with_alt_shortcuts(self, alt_shortcuts: bool) -> FieldKeyRules {
        FieldKeyRules {
            alt_shortcuts,
            ..self
        }
    }
}
