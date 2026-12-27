//! A key through the keystroke manager (desktop spec §8.1, item 5): while a field the store
//! serves has the focus, each `WM_KEYDOWN` and `WM_KEYUP` is offered to the text services before
//! the app hears of it, as Microsoft's `ITfKeystrokeMgr::TestKeyDown` documentation shows: the
//! test first, and the key itself only when the test says a text service eats it.
//!
//! No other key is offered: a system key (`WM_SYSKEYDOWN`, with Alt or F10) stays the app's and
//! Windows', a key that carries a character a program sent (`VK_PACKET`: an autofill, a password
//! manager) goes to the app as that character, and with no field, or a secret, the host offers a
//! text service no key at all.

use super::TsfFocus;
use crate::messages::key::{WM_KEYDOWN, WM_KEYUP};
use crate::tsf_map::S_OK;

/// The virtual key of a character a program sent with `SendInput` (`KEYEVENTF_UNICODE`).
const VK_PACKET: usize = 0xE7;

/// Whether the key message `msg` of the virtual key `wparam` goes to the keystroke manager while
/// the window's text services have `focus`: `Some(true)` for a press, `Some(false)` for a
/// release, `None` for neither.
pub(crate) fn offered(msg: u32, wparam: usize, focus: TsfFocus) -> Option<bool> {
    if !focus.is_field() || wparam == VK_PACKET {
        return None;
    }
    match msg {
        WM_KEYDOWN => Some(true),
        WM_KEYUP => Some(false),
        _ => None,
    }
}

/// Whether a text service ate a key, from the keystroke manager's answers, each a result and a
/// flag: the test's (`TestKeyDown` or `TestKeyUp`), and the act's (`KeyDown` or `KeyUp`), which
/// `act` asks for only when the test succeeded and said a text service eats it. `S_FALSE` (no
/// text service listens) eats nothing.
pub(crate) fn eaten(test: (i32, bool), act: impl FnOnce() -> (i32, bool)) -> bool {
    let ate = |(result, eaten): (i32, bool)| result == S_OK && eaten;
    ate(test) && ate(act())
}
