//! Where a pressed key is on the keyboard ([`KeyCode`]), from the number each platform gives:
//! [`evdev_key_code`] for Linux and Android, [`windows_key_code`] for Windows. Also the check of
//! a function key's number ([`function_key`]).
//!
//! A number the tables have no key for is [`KeyCode::UNKNOWN`]: the event still reaches the app,
//! with its [`Key`] alone. A code tells what was typed, so nothing here prints one or panics
//! with one.

use framebind_core::{Key, KeyCode};

mod evdev;
mod windows;

pub use evdev::evdev_key_code;
pub use windows::windows_key_code;

/// The highest function key a keyboard has, so the highest number of a [`Key::F`].
pub const MAX_FUNCTION_KEY: u8 = 24;

/// Function key `number` as a [`Key`], or `None` outside 1 to [`MAX_FUNCTION_KEY`].
#[must_use]
pub fn function_key(number: u32) -> Option<Key> {
    let number = u8::try_from(number).ok()?;
    (1..=MAX_FUNCTION_KEY)
        .contains(&number)
        .then_some(Key::F(number))
}

/// `pairs` (a platform's code, the key) as an array that the code indexes. It runs at compile
/// time, where a code past `CODES` or named twice fails the build.
const fn table<const CODES: usize>(pairs: &[(usize, KeyCode)]) -> [KeyCode; CODES] {
    let mut table = [KeyCode::UNKNOWN; CODES];
    let mut next = 0;
    while next < pairs.len() {
        let (code, key) = pairs[next];
        assert!(table[code].usage() == 0, "a code has one key");
        table[code] = key;
        next += 1;
    }
    table
}

/// The key `table` has for `code`, which may be any number.
fn look_up(table: &[KeyCode], code: u32) -> KeyCode {
    usize::try_from(code)
        .ok()
        .and_then(|code| table.get(code))
        .copied()
        .unwrap_or(KeyCode::UNKNOWN)
}

#[cfg(test)]
mod tests;
