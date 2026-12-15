//! The field's read-only value ([`TextField::read_only`]) and what reads it.

use framebind_core::Memo;

use super::TextField;

impl TextField {
    /// Read-only while `read_only` returns true: the field shows its text and keeps its
    /// selection, but takes no edit. It follows the signals the closure reads, so a view and
    /// edit toggle changes it with no rebuild; always editable without it. A closure and not a
    /// flag, because the value changes while the field is shown.
    ///
    /// While read-only:
    /// - **Focus and reading:** the field takes the focus by tap, Tab and accessibility
    ///   action, and a screen reader is told it is read-only (it keeps its text input role,
    ///   its text and its selection).
    /// - **Selecting and copying:** a double tap, a long press, its drag, Select all and the
    ///   handles select as in an editable field, and Copy (Ctrl+C, the menu) copies as
    ///   [`TextField::allow_copy`] and a [`secret_field`](crate::secret_field)'s own rules say.
    ///   The menu offers only Copy and Select all; Cut and Paste do nothing from the menu, the
    ///   keyboard shortcuts and the software keyboard. The keys that move the caret and extend
    ///   the selection work too.
    /// - **No edit:** no typing, paste, cut, Backspace, Delete or composition changes the text,
    ///   [`TextField::on_change`] is not called, and Enter types no newline in a
    ///   [multiline](TextField::multiline) field. A key that would edit is not handled, so the
    ///   platform may act on it.
    /// - **No keyboard:** the on-screen keyboard is not started or shown, and one that was up
    ///   (the field turned read-only while it had the focus) is hidden, with any composition
    ///   ended and its text kept.
    /// - **Look:** drawn as an editable field at rest (its fill, a 1 dp border, the text in
    ///   `OnSurface`), with no caret and no caret handle; while it has the focus its border is
    ///   2 dp `Primary`, the field's only focus indicator. The [`TextField::on_enter`] action
    ///   still runs, since Enter does not edit.
    ///
    /// A [`secret_field`](crate::secret_field) takes the option too: it stays masked, its eye
    /// shows and masks it, and it copies only while it shows. [`TextField::enabled`] still
    /// decides whether the field can be focused at all, and a disabled field is dimmed whether
    /// or not it is read-only.
    pub fn read_only(mut self, read_only: impl Fn() -> bool + 'static) -> Self {
        self.read_only = Some(Box::new(read_only));
        self
    }
}

/// Whether a field following `read_only` is read-only now (tracked): never without a value.
pub(super) fn is_read_only(read_only: Option<Memo<bool>>) -> bool {
    read_only.is_some_and(|m| m.get())
}
