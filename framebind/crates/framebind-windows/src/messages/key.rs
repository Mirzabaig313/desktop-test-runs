//! The key messages (`WM_KEYDOWN`, `WM_KEYUP` and their system twins). What each key means is
//! [`crate::keys`]'s.

use std::fmt;

pub(crate) const WM_KEYDOWN: u32 = 0x0100;
pub(crate) const WM_KEYUP: u32 = 0x0101;
pub(crate) const WM_SYSKEYDOWN: u32 = 0x0104;
pub(crate) const WM_SYSKEYUP: u32 = 0x0105;

/// The last virtual key Windows names; 0 and 0xFF are no keys.
const LAST_VIRTUAL_KEY: u16 = 0xFE;

/// The bits of a key message's `lparam`: the scan code is bits 16 to 23.
const SCAN_CODE_SHIFT: u32 = 16;
const EXTENDED_BIT: isize = 1 << 24;
const WAS_DOWN_BIT: isize = 1 << 30;

/// One decoded key message.
///
/// Its `Debug` prints neither the virtual key nor the scan code: each says which key was typed,
/// which may be part of a password.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyMessage {
    /// The key under the user's layout, 1 to 0xFE.
    pub(crate) virtual_key: u16,
    /// The key's place on the keyboard, with `extended`.
    pub(crate) scan_code: u8,
    /// The key is one of the extended set (the arrows beside the numpad, the right Ctrl).
    pub(crate) extended: bool,
    /// A press of a key that was already down: the keyboard repeats it.
    pub(crate) repeat: bool,
    pub(crate) released: bool,
    /// A system key message: Alt is held, or the key is F10.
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

/// Decodes one key message; `None` for any other, and for a virtual key out of range.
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

/// The scan code and the extended bit of a key or character message's `lparam`: where its key
/// is on the keyboard.
pub(crate) fn key_place(lparam: isize) -> (u8, bool) {
    (
        (lparam >> SCAN_CODE_SHIFT & 0xFF) as u8,
        lparam & EXTENDED_BIT != 0,
    )
}

/// Whether the key of a key or character message was already down before it.
pub(super) fn was_down(lparam: isize) -> bool {
    lparam & WAS_DOWN_BIT != 0
}
