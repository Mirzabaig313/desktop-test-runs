//! What keys do in a focused field where platforms differ ([`FieldKeyRules`]).

/// The keys of a focused field that only some platforms have. The host says which its platform
/// has, once at start, with [`App::set_field_key_rules`](crate::App::set_field_key_rules).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FieldKeyRules {
    /// Shift+Insert pastes, Ctrl+Insert copies and Shift+Delete cuts, as Ctrl+V, Ctrl+C and Ctrl+X
    /// do, each with no other modifier held. Where it is false, a field leaves Insert alone and
    /// Shift+Delete deletes after the cursor.
    pub clipboard_keys: bool,
    /// A character with Alt held is no text: the field leaves it to a
    /// [shortcut](crate::BuildCx::on_shortcut) or the platform, with Ctrl held too. Where it is
    /// false, a character with Alt alone is typed, because the platform's Alt makes characters
    /// (Option). A host sends no Alt with a character AltGr made, so it is text either way.
    pub alt_shortcuts: bool,
}

impl FieldKeyRules {
    /// Neither rule.
    #[must_use]
    pub const fn new() -> FieldKeyRules {
        FieldKeyRules {
            clipboard_keys: false,
            alt_shortcuts: false,
        }
    }

    /// With [`FieldKeyRules::clipboard_keys`] set.
    #[must_use]
    pub const fn with_clipboard_keys(self, clipboard_keys: bool) -> FieldKeyRules {
        FieldKeyRules {
            clipboard_keys,
            ..self
        }
    }

    /// With [`FieldKeyRules::alt_shortcuts`] set.
    #[must_use]
    pub const fn with_alt_shortcuts(self, alt_shortcuts: bool) -> FieldKeyRules {
        FieldKeyRules {
            alt_shortcuts,
            ..self
        }
    }
}
