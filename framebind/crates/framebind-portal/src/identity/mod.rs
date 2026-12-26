//! The app's id, by which the portal and the desktop know the program.
//!
//! The portal takes the id of a program outside a sandbox from the systemd unit it runs in, which
//! has none when a terminal started it. The registry lets the program name itself, for one
//! connection (`xdg-desktop-portal` 1.19.4 and later).

use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::sync::OnceLock;

use futures_lite::FutureExt;
use zbus::Connection;
use zbus::zvariant::Value;

use crate::connection::{PORTAL, PORTAL_PATH, drive, within};

/// The longest app id, in bytes: with `.desktop` behind it, a file name of 255 bytes.
pub const MAX_APP_ID_BYTES: usize = 247;

const REGISTRY: &str = "org.freedesktop.host.portal.Registry";

/// The longest [`register`] waits for the portal, in milliseconds. It also starts one that does not
/// run.
const MAX_REGISTER_MS: u32 = 1_000;

static APP_ID: OnceLock<String> = OnceLock::new();

/// Why [`set_app_id`] refused an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AppIdError {
    /// It is no id that a desktop takes.
    Invalid,
    /// The process has one.
    AlreadySet,
}

impl fmt::Display for AppIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AppIdError::Invalid => "the app id is not valid",
            AppIdError::AlreadySet => "the app id is set already",
        })
    }
}

impl Error for AppIdError {}

/// Sets the app's id for the whole process, once, before a half's first call. The host does it.
///
/// An id is the name of the app's `.desktop` file without `.desktop`: at least two parts split by
/// `.`, each of ASCII letters, digits, `_` and `-` and not starting with a digit, of
/// [`MAX_APP_ID_BYTES`] bytes at most. GNOME takes no other (GLib's `g_application_id_is_valid`).
///
/// # Errors
///
/// [`AppIdError::Invalid`] for another text, and [`AppIdError::AlreadySet`] for a second id.
pub fn set_app_id(id: &str) -> Result<(), AppIdError> {
    if !is_app_id(id) {
        return Err(AppIdError::Invalid);
    }
    APP_ID
        .set(id.to_owned())
        .map_err(|_| AppIdError::AlreadySet)
}

/// The app's id, when the host set one.
pub fn app_id() -> Option<&'static str> {
    APP_ID.get().map(String::as_str)
}

fn is_app_id(id: &str) -> bool {
    let is_part = |part: &str| {
        let bytes = part.as_bytes();
        let is_taken = |byte: &u8| byte.is_ascii_alphanumeric() || b"_-".contains(byte);
        bytes.first().is_some_and(|first| !first.is_ascii_digit()) && bytes.iter().all(is_taken)
    };
    id.len() <= MAX_APP_ID_BYTES && id.contains('.') && id.split('.').all(is_part)
}

/// Tells the portal the app's id for `connection`; without one it sends nothing.
///
/// [`connect`](crate::connect) does this before any other call. A half that keeps a connection does
/// it again before each use: a portal that restarted knows the connection no more, and would take
/// the app for another one. It waits for the answer, for at most 1,000 ms, since a portal may carry
/// a call behind it out first (1.19.4 and 1.20.0). An error changes nothing: "registered too late"
/// is the usual one of a second time, and a portal that has no registry, no `.desktop` file for the
/// id, or a sandboxed app goes on with the id it found itself.
pub async fn register(connection: &Connection) {
    let Some(id) = app_id() else {
        return;
    };
    let register = async {
        let options = HashMap::<&str, Value<'_>>::new();
        let _ = connection
            .call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(REGISTRY),
                "Register",
                &(id, options),
            )
            .await;
    };
    let _ = within(MAX_REGISTER_MS, register.or(drive(connection))).await;
}

#[cfg(test)]
mod tests;
