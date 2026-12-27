//! The search field: a text field in the look's search shape, with a magnifier before the text
//! and a clear button after it. [`search_field`] builds it.

use framebind_core::{
    BuildCx, Capitalize, EditBuffer, ElementId, EnabledValue, EnterAction, FocusHandle, Signal,
    View,
};

use crate::TextValue;
use crate::field::{TextField, text_field};

/// The box's accessibility name without a [`SearchField::label`], and the placeholder without a
/// [`SearchField::placeholder`].
const DEFAULT_SEARCH: &str = "Search";

/// The clear button's accessibility name without a [`SearchField::clear_label`].
const DEFAULT_CLEAR: &str = "Clear search";

/// A search field: see [`search_field`].
#[must_use]
pub struct SearchField {
    field: TextField,
    placeholder: TextValue,
    label: TextValue,
    clear_label: TextValue,
}

/// A one-line search field over `text`: the look's search shape (`Controls::search`: a rounded
/// rectangle on `Surface` with a `FieldBorder` line in the default look, a capsule on `Fill` in
/// Glass), a magnifier in `OnSurfaceFaint` before the text, and, while the text is not empty, a
/// clear button at the end. The text is plain (`InputKind::Text`, no capitals). It is not for a
/// secret: over a secret buffer it is masked, with a password field's eye in the clear button's place.
///
/// It is a text field in everything else: the same sizes, border while focused, touch, selection
/// handles and menu, and keyboard. The clear button empties the text and takes no focus, so a
/// field that had the focus keeps it and the keyboard stays. Escape does the same while the
/// field has the focus and holds text; with no text, or no focus, it is not taken.
///
/// To accessibility services the box is a text input named by [`SearchField::label`] ("Search"
/// by default), and the clear button, present only while the text is not empty, a button named
/// by [`SearchField::clear_label`] ("Clear search"). The clear button is a Tab stop while it is
/// shown.
pub fn search_field(text: Signal<EditBuffer>) -> SearchField {
    SearchField {
        field: text_field(text).capitalize(Capitalize::None),
        placeholder: TextValue::from(DEFAULT_SEARCH),
        label: TextValue::from(DEFAULT_SEARCH),
        clear_label: TextValue::from(DEFAULT_CLEAR),
    }
}

impl SearchField {
    /// Shown in `OnSurfaceMuted` while the field is empty ("Search" by default). A closure
    /// follows the signals it reads.
    pub fn placeholder(mut self, s: impl Into<TextValue>) -> Self {
        self.placeholder = s.into();
        self
    }

    /// The box's accessibility name, in place of "Search": it names the field, where the
    /// placeholder says what it searches.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = label.into();
        self
    }

    /// The clear button's accessibility name, in place of "Clear search".
    pub fn clear_label(mut self, label: impl Into<TextValue>) -> Self {
        self.clear_label = label.into();
        self
    }

    /// Called with the text after each change of it, as [`TextField::on_change`], and so after
    /// the clear button or Escape empties it.
    pub fn on_change(mut self, f: impl FnMut(&str) + 'static) -> Self {
        self.field = self.field.on_change(f);
        self
    }

    /// The keyboard's Enter key shows `a` and calls `f`, as [`TextField::on_enter`]; use
    /// [`EnterAction::Search`] for a search key.
    pub fn on_enter(mut self, a: EnterAction, f: impl FnMut() + 'static) -> Self {
        self.field = self.field.on_enter(a, f);
        self
    }

    /// Enabled while `enabled` reads true, as [`TextField::enabled`]; the clear button is
    /// disabled with it.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.field = self.field.enabled(enabled);
        self
    }

    /// Takes only the characters `f` accepts, as [`TextField::accept`].
    pub fn accept(mut self, f: impl Fn(char) -> bool + 'static) -> Self {
        self.field = self.field.accept(f);
        self
    }

    /// Takes at most `n` characters, as [`TextField::max_chars`].
    pub fn max_chars(mut self, n: usize) -> Self {
        self.field = self.field.max_chars(n);
        self
    }

    /// Lets app code move the focus to the field, as [`TextField::focus_handle`].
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
