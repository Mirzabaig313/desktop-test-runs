//! S5, a form: labelled fields with borders, a masked secret field and a primary button.

use framebind_core::{EditBuffer, FocusHandle, View, signal};
use framebind_widgets::{SPACE, TypeRole, button, column, secret_field, text, text_field};

/// The secret field's fixture text: never shown, only its mask.
pub(crate) const SECRET: &str = "fixture-only";

/// The form; `focus` focuses its first field.
pub(super) fn page(focus: FocusHandle) -> impl View {
    let name = signal(EditBuffer::new("Fixture name"));
    let note = signal(EditBuffer::new("A fixed note"));
    let mut hidden = EditBuffer::new_secret();
    hidden.set_text(SECRET);
    let secret = signal(hidden);
    column((
        label("Name"),
        text_field(name).placeholder("Name").focus_handle(&focus),
        label("Note"),
        text_field(note).placeholder("Note"),
        label("Password"),
        secret_field(secret).placeholder("Password"),
        button("Save"),
    ))
    .gap(SPACE.s)
    .padding(SPACE.l)
}

fn label(s: &'static str) -> impl View {
    text(s).style(TypeRole::Label)
}
