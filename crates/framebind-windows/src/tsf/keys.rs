//! Which keys go to the text services before the app: the presses and releases while a field that
//! the store serves has the focus. Without a field or in a secret one, a text service gets no key
//! at all.

use super::TsfFocus;
use crate::keys::VK_PACKET;
use crate::messages::key::{WM_KEYDOWN, WM_KEYUP};
use crate::tsf_map::S_OK;

/// `Some(true)` for a press to offer, `Some(false)` for a release. A character that a program sent
/// (`VK_PACKET`) goes straight to the app.
pub(crate) fn offered(msg: u32, wparam: usize, focus: TsfFocus) -> Option<bool> {
    if !focus.is_field() || wparam == usize::from(VK_PACKET) {
        return None;
    }
    match msg {
        WM_KEYDOWN => Some(true),
        WM_KEYUP => Some(false),
        _ => None,
    }
}

/// Whether a text service took a key. `test` is the result and the flag of `TestKeyDown` or
/// `TestKeyUp`. `act` calls `KeyDown` or `KeyUp`, and only after a test that says a text service
/// wants the key. Any result but `S_OK` takes nothing: `S_FALSE` means that no text service
/// listens.
pub(crate) fn eaten(test: (i32, bool), act: impl FnOnce() -> (i32, bool)) -> bool {
    let ate = |(result, eaten): (i32, bool)| result == S_OK && eaten;
    ate(test) && ate(act())
}
