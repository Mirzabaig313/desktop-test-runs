//! The token with which the app's window may come to the front: a desktop sends it with the call for a
//! tap, the half that got the call keeps it, and the host gives it to the compositor.
//!
//! One slot serves the process, since the two sides know nothing of each other. The token is a text
//! for the compositor alone, and any program of the user can have made it up.

use std::sync::{Mutex, MutexGuard, PoisonError};

#[cfg(test)]
mod tests;

/// The longest activation token, in bytes. A longer one is not kept.
pub const MAX_ACTIVATION_TOKEN_BYTES: usize = 1_024;

static TOKEN: Slot = Slot::new();

/// Keeps `token` for [`take_activation_token`], in the place of one that nobody took. False, with
/// nothing changed, for a text that is empty, longer than [`MAX_ACTIVATION_TOKEN_BYTES`] or not
/// printable ASCII.
///
/// A half keeps it before it tells the app of the call, so that the wake which that makes finds it.
pub fn keep_activation_token(token: &str) -> bool {
    TOKEN.keep(token)
}

/// The token of the newest tap, once: the next call gives `None` until another one is kept.
pub fn take_activation_token() -> Option<String> {
    TOKEN.take()
}

/// The place of one token.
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

    /// A poisoned lock is taken over: only moves of a text run under it.
    fn lock(&self) -> MutexGuard<'_, Option<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn is_token(text: &str) -> bool {
    let is_printable = |byte: u8| byte == b' ' || byte.is_ascii_graphic();
    (1..=MAX_ACTIVATION_TOKEN_BYTES).contains(&text.len()) && text.bytes().all(is_printable)
}
