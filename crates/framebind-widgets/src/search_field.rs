//! The search field: a text field with a magnifier and a clear button.

use framebind_core::{
    BuildCx, Capitalize, EditBuffer, ElementId, EnabledValue, EnterAction, FocusHandle, Signal,
    View,
};

use crate::TextValue;
use crate::field::{TextField, text_field};

const DEFAULT_SEARCH: &str = "Search";

const DEFAULT_CLEAR: &str = "Clear search";

/// A search field: see [`search_field`].
#[must_use]
pub struct SearchField {
    field: TextField,
    placeholder: TextValue,
    label: TextValue,
    clear_label: TextValue,
}

/// A one-line search field over `text`, with a magnifier before the text and a button that clears
/// it. Everything else is as in a [`text_field`], and the look sets its shape.
///
/// Escape also clears the text while the field has the focus. Clearing keeps the focus and the
/// keyboard.
///
/// Screen readers get a text input with the name [`SearchField::label`], and a button with the name
/// [`SearchField::clear_label`] while there is text.
///
/// Do not use it for secrets.
pub fn search_field(text: Signal<EditBuffer>) -> SearchField {
    SearchField {
        field: text_field(text).capitalize(Capitalize::None),
        placeholder: TextValue::from(DEFAULT_SEARCH),
        label: TextValue::from(DEFAULT_SEARCH),
        clear_label: TextValue::from(DEFAULT_CLEAR),
    }
}

impl SearchField {
    /// The text shown while the field is empty. "Search" by default.
    pub fn placeholder(mut self, s: impl Into<TextValue>) -> Self {
        self.placeholder = s.into();
        self
    }

    /// The name for screen readers. "Search" by default.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = label.into();
        self
    }

    /// The clear button's name for screen readers. "Clear search" by default.
    pub fn clear_label(mut self, label: impl Into<TextValue>) -> Self {
        self.clear_label = label.into();
        self
    }

    /// Called with the text after each change of it, also when it is cleared. See
    /// [`TextField::on_change`].
    pub fn on_change(mut self, f: impl FnMut(&str) + 'static) -> Self {
        self.field = self.field.on_change(f);
        self
    }

    /// Labels the keyboard's Enter key `a`, such as [`EnterAction::Search`], and calls `f` when it
    /// is pressed. See [`TextField::on_enter`].
    pub fn on_enter(mut self, a: EnterAction, f: impl FnMut() + 'static) -> Self {
        self.field = self.field.on_enter(a, f);
        self
    }

    /// Enabled while `enabled` reads true, with its clear button. See [`TextField::enabled`].
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.field = self.field.enabled(enabled);
        self
    }

    /// Takes only the characters for which `f` returns true. See [`TextField::accept`].
    pub fn accept(mut self, f: impl Fn(char) -> bool + 'static) -> Self {
        self.field = self.field.accept(f);
        self
    }

    /// Takes at most `n` characters. See [`TextField::max_chars`].
    pub fn max_chars(mut self, n: usize) -> Self {
        self.field = self.field.max_chars(n);
        self
    }

    /// Lets the app move the focus to the field. See [`TextField::focus_handle`].
    pub fn focus_handle(mut self, handle: &FocusHandle) -> Self {
        self.field = self.field.focus_handle(handle);
        self
    }
}

impl View for SearchField {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let SearchField {
            field,
            placeholder,
            label,
            clear_label,
        } = self;
        field
            .placeholder(placeholder)
            .with_search_slots(Some(label.into_reader()), clear_label.into_reader())
            .build(cx)
    }
}
