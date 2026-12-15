//! The field's focus handle ([`TextField::focus_handle`]).

use framebind_core::FocusHandle;

use super::TextField;

impl TextField {
    /// Binds `handle` to the field's box, the element that takes the field's focus (the one
    /// [`View::build`](framebind_core::View::build) returns), so that
    /// [`handle.focus()`](FocusHandle::focus) moves the focus to the field as a tap does: the
    /// keyboard starts for it, through the same request, and nothing else opens. On a
    /// [`secret_field`](crate::secret_field) it focuses the box, never the eye, and the secret
    /// stays masked; a shown secret on another field masks again as the focus leaves it. It
    /// does nothing while the field is [disabled](TextField::enabled), gone, hidden, or behind
    /// a modal element (see [`FocusHandle`]). Binding rebuilds nothing.
    ///
    /// The sign-in pattern: the keyboard's Next on one field focuses the next one.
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
