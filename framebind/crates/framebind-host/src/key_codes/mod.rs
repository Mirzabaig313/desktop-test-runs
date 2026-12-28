//! The physical key ([`KeyCode`]) for the number that a platform gives, and the check of a function
//! key's number.
//!
//! A key code reveals what was typed, so nothing here logs one or panics with one.

use framebind_core::{Key, KeyCode};

mod evdev;
mod windows;

pub use evdev::evdev_key_code;
pub use windows::windows_key_code;

/// The highest number of a [`Key::F`].
pub const MAX_FUNCTION_KEY: u8 = 24;

/// Function key `number`, or `None` outside 1 to [`MAX_FUNCTION_KEY`].
#[must_use]
pub fn function_key(number: u32) -> Option<Key> {
    let number = u8::try_from(number).ok()?;
    (1..=MAX_FUNCTION_KEY)
        .contains(&number)
        .then_some(Key::F(number))
}

/// Builds a table indexed by the platform's code. Evaluated at compile time, where a code that is
/// out of range or named twice fails the build.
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

fn look_up(table: &[KeyCode], code: u32) -> KeyCode {
    usize::try_from(code)
        .ok()
        .and_then(|code| table.get(code))
        .copied()
        .unwrap_or(KeyCode::UNKNOWN)
}

#[cfg(test)]
mod tests;
