//! The key messages. [`crate::keys`] says what a key means.

use std::fmt;

pub(crate) const WM_KEYDOWN: u32 = 0x0100;
pub(crate) const WM_KEYUP: u32 = 0x0101;
pub(crate) const WM_SYSKEYDOWN: u32 = 0x0104;
pub(crate) const WM_SYSKEYUP: u32 = 0x0105;

/// 0 and 0xFF are no keys.
const LAST_VIRTUAL_KEY: u16 = 0xFE;

/// In `lparam`. The scan code has 8 bits.
const SCAN_CODE_SHIFT: u32 = 16;
const EXTENDED_BIT: isize = 1 << 24;
const WAS_DOWN_BIT: isize = 1 << 30;

/// `Debug` leaves out the virtual key and the scan code, since either may be part of a password.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyMessage {
    /// Under the user's layout, 1 to 0xFE.
    pub(crate) virtual_key: u16,
    /// Together with `extended`, the key's place on the keyboard.
    pub(crate) scan_code: u8,
    /// Such as the arrows beside the number pad, or the right Ctrl.
    pub(crate) extended: bool,
    /// The key was already down.
    pub(crate) repeat: bool,
    pub(crate) released: bool,
    /// Alt is held, or the key is F10.
    pub(crate) system: bool,
}

impl fmt::Debug for KeyMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyMessage")
            .field("repeat", &self.repeat)
            .field("released", &self.released)
            .field("system", &self.system)
            .finish_non_exhaustive()
    }
}

/// `None` for another message and for a virtual key out of range.
pub(crate) fn key(msg: u32, wparam: usize, lparam: isize) -> Option<KeyMessage> {
    let (released, system) = match msg {
        WM_KEYDOWN => (false, false),
        WM_KEYUP => (true, false),
        WM_SYSKEYDOWN => (false, true),
        WM_SYSKEYUP => (true, true),
        _ => return None,
    };
    let virtual_key = u16::try_from(wparam)
        .ok()
        .filter(|key| (1..=LAST_VIRTUAL_KEY).contains(key))?;
    let (scan_code, extended) = key_place(lparam);
    Some(KeyMessage {
        virtual_key,
        scan_code,
        extended,
        repeat: !released && was_down(lparam),
        released,
        system,
    })
}

/// The scan code and the extended bit of a key or character message.
pub(crate) fn key_place(lparam: isize) -> (u8, bool) {
    (
        (lparam >> SCAN_CODE_SHIFT & 0xFF) as u8,
        lparam & EXTENDED_BIT != 0,
    )
}

/// Whether the key was down before this message.
pub(super) fn was_down(lparam: isize) -> bool {
    lparam & WAS_DOWN_BIT != 0
}
