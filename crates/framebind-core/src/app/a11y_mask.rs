//! Whether a secret the user revealed reaches the accessibility tree as its text or as the mask.

use super::App;
use crate::InputKind;

impl App {
    /// Masks a secret in the accessibility tree even while the user has revealed it: the field
    /// is then a `PasswordInput` of bullets, as an unrevealed one is. Off by default, so a
    /// revealed password is read out as Android reads a shown one. The Windows host turns it on,
    /// since UI Automation's clients take a field's value and text with no password rule of
    /// their own once it is no password (D-DESKTOP-09). Set before the first tree.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn mask_revealed_secrets(&mut self, on: bool) {
        self.a11y_mask_revealed = on;
    }

    /// The kind a text input's accessibility node is built for: a revealed secret is built as an
    /// unrevealed one while [`App::mask_revealed_secrets`] is on.
    pub(super) fn a11y_kind(&self, kind: InputKind) -> InputKind {
        match kind {
            InputKind::Secret { revealed: true } if self.a11y_mask_revealed => {
                InputKind::Secret { revealed: false }
            }
            kind => kind,
        }
    }
}
