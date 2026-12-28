//! Whether a revealed secret reaches the accessibility tree as text or as its mask.

use super::App;
use crate::InputKind;

impl App {
    /// Keeps a secret masked in the accessibility tree while the user has revealed it. Off by
    /// default, so a revealed password is read out, as on Android. The Windows host turns it on,
    /// since UI Automation clients have no password rule of their own for a revealed field. Set
    /// before the first tree.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn mask_revealed_secrets(&mut self, on: bool) {
        self.a11y_mask_revealed = on;
    }

    /// The kind a text input's accessibility node is built for.
    pub(super) fn a11y_kind(&self, kind: InputKind) -> InputKind {
        match kind {
            InputKind::Secret { revealed: true } if self.a11y_mask_revealed => {
                InputKind::Secret { revealed: false }
            }
            kind => kind,
        }
    }
}
