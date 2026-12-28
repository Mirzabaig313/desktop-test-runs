//! Text from an autofill service.

use framebind_core::AutofillId;
use zeroize::Zeroizing;

use super::HostCore;
use crate::utf16;

impl HostCore {
    /// Fills the field `id` with the autofill service's text (`App::autofill`). True if the field
    /// took it. An invalid id or text is refused silently. The UTF-8 copy is always wiped. The
    /// caller wipes `text`.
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
