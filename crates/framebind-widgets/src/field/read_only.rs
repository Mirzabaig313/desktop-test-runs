//! [`TextField::read_only`].

use framebind_core::Memo;

use super::TextField;

impl TextField {
    /// Read-only while `read_only` returns true. The closure follows the signals it reads.
    ///
    /// A read-only field takes the focus, and its text can be selected and copied under the same
    /// rules as in an editable field. Nothing changes the text: no key, paste, cut or composition.
    /// It shows no keyboard and no caret. The [`TextField::on_enter`] action still runs. Screen
    /// readers read it as read-only.
    pub fn read_only(mut self, read_only: impl Fn() -> bool + 'static) -> Self {
        self.read_only = Some(Box::new(read_only));
        self
    }
}

/// Tracked. False without a value.
pub(super) fn is_read_only(read_only: Option<Memo<bool>>) -> bool {
    read_only.is_some_and(|m| m.get())
}
