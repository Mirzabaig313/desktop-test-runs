//! The token that lets the app's window come to the front. The desktop sends it with the call for a
//! tap, the half that got the call keeps it here, and the host gives it to the compositor.
//!
//! There is one slot for the process. Any program of the user can send a token, so it proves
//! nothing.

use std::sync::{Mutex, MutexGuard, PoisonError};

#[cfg(test)]
mod tests;

/// The longest activation token, in bytes. A longer one is not kept.
pub const MAX_ACTIVATION_TOKEN_BYTES: usize = 1_024;

static TOKEN: Slot = Slot::new();

/// Keeps `token` for [`take_activation_token`], replacing one that nobody took. Returns false and
/// changes nothing for a text that is empty, longer than [`MAX_ACTIVATION_TOKEN_BYTES`] or not
/// printable ASCII.
///
/// Keep it before telling the app of the tap, so that the host finds it when the app wakes.
pub fn keep_activation_token(token: &str) -> bool {
    TOKEN.keep(token)
}

/// Takes the newest token. The next call gives `None` until another one is kept.
pub fn take_activation_token() -> Option<String> {
    TOKEN.take()
}

struct Slot(Mutex<Option<String>>);

impl Slot {
    const fn new() -> Slot {
        Slot(Mutex::new(None))
    }

    fn keep(&self, token: &str) -> bool {
        if !is_token(token) {
            return false;
        }
        *self.lock() = Some(token.to_owned());
        true
    }

    fn take(&self) -> Option<String> {
        self.lock().take()
    }

    /// A poisoned lock is safe to use: only moves run under it.
    fn lock(&self) -> MutexGuard<'_, Option<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn is_token(text: &str) -> bool {
    let is_printable = |byte: u8| byte == b' ' || byte.is_ascii_graphic();
    (1..=MAX_ACTIVATION_TOKEN_BYTES).contains(&text.len()) && text.bytes().all(is_printable)
}
