//! The text an autofill service gives for one of the app's fields, on its way from the platform
//! shell to the app.

use framebind_core::AutofillId;
use zeroize::Zeroizing;

use super::HostCore;
use crate::utf16;

impl HostCore {
    /// The text the user's autofill service gives for the field numbered `id`
    /// (`App::autofill`). True when the field took it, so a frame is wanted. Refused, with nothing
    /// changed and nothing logged: an id that is not positive, a text that is too long or not
    /// valid UTF-16 ([`utf16::decode_utf16`]), and whatever `App::autofill` refuses. The UTF-8 copy
    /// is wiped, on a refusal and a panic too; the caller wipes `text`.
    pub fn autofill(&mut self, id: i32, text: &[u16]) -> bool {
        let Some(id) = AutofillId::new(id) else {
            return false;
        };
        let Some(text) = utf16::decode_utf16(text).map(Zeroizing::new) else {
            return false;
        };
        let filled = self.app.autofill(id, &text);
        self.frame_due |= filled;
        filled
    }
}
