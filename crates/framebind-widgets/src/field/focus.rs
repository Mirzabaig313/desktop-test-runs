//! [`TextField::focus_handle`].

use framebind_core::FocusHandle;

use super::TextField;

impl TextField {
    /// Binds `handle` to the field, so that [`handle.focus()`](FocusHandle::focus) gives it the
    /// focus and brings up the keyboard. A secret stays masked. It does nothing while the field is
    /// [disabled](TextField::enabled), gone, hidden or behind a dialog.
    ///
    /// For example, Next on the keyboard moves from one field to the other:
    ///
    /// ```
    /// use framebind_core::{EditBuffer, EnterAction, FocusHandle, InputKind, Signal, View};
    /// use framebind_widgets::{column, secret_field, text_field};
    ///
    /// fn sign_in(email: Signal<EditBuffer>, password: Signal<EditBuffer>) -> impl View {
    ///     let password_handle = FocusHandle::new();
    ///     column((
    ///         text_field(email)
    ///             .placeholder("Email")
    ///             .kind(InputKind::Email)
    ///             .on_enter(EnterAction::Next, move || password_handle.focus()),
    ///         secret_field(password)
    ///             .placeholder("Password")
    ///             .focus_handle(&password_handle),
    ///     ))
    /// }
    /// ```
    pub fn focus_handle(mut self, handle: &FocusHandle) -> Self {
        self.focus_handle = Some(*handle);
        self
    }
}
