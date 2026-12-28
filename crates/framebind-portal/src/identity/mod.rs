//! The app's id, by which the portal and the desktop know the program.
//!
//! The portal takes the id of an unsandboxed program from its systemd unit, and a program started
//! in a terminal has none. The registry (`xdg-desktop-portal` 1.19.4 and later) lets a program name
//! itself, once per connection.

use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::task::{Poll, Waker};

use futures_lite::FutureExt;
use futures_lite::future::poll_fn;
use zbus::Variant;

use crate::clock::Clock;
use crate::connection::{Connection, NO_REPLY, PORTAL, PORTAL_PATH, drive, error_name};

/// The longest app id, in bytes. With `.desktop` it makes a file name of 255 bytes, the limit on
/// Linux.
pub const MAX_APP_ID_BYTES: usize = 247;

const REGISTRY: &str = "org.freedesktop.host.portal.Registry";

/// The longest [`register`] waits for the portal, in milliseconds. The call also starts a portal
/// that does not run.
const MAX_REGISTER_MS: u32 = 1_000;

static APP_ID: OnceLock<String> = OnceLock::new();

static WAITING: Mutex<Vec<Waker>> = Mutex::new(Vec::new());

/// Why [`set_app_id`] refused an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AppIdError {
    /// Not an id that desktops accept.
    Invalid,
    /// The process already has an id.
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

/// Sets the app's id for the whole process, once. The host calls it before a half's first call.
///
/// The id is the name of the app's `.desktop` file without `.desktop`: at least two parts separated
/// by `.`, each made of ASCII letters, digits, `_` and `-` and not starting with a digit, at most
/// [`MAX_APP_ID_BYTES`] bytes in all. GNOME accepts no other (GLib's `g_application_id_is_valid`).
///
/// # Errors
///
/// [`AppIdError::Invalid`] for any other text, [`AppIdError::AlreadySet`] for a second id.
pub fn set_app_id(id: &str) -> Result<(), AppIdError> {
    if !is_app_id(id) {
        return Err(AppIdError::Invalid);
    }
    let is_set = APP_ID.set(id.to_owned());
    is_set.map_err(|_| AppIdError::AlreadySet)?;
    let waiting = std::mem::take(&mut *WAITING.lock().unwrap_or_else(PoisonError::into_inner));
    for waker in waiting {
        waker.wake();
    }
    Ok(())
}

/// The app's id, if the host has set one.
pub fn app_id() -> Option<&'static str> {
    APP_ID.get().map(String::as_str)
}

/// Waits until the host has set the app's id. An app makes its halves before that, so a half that
/// needs the id before its first call waits for it here.
///
/// There is no time limit: wrap it in [`within`](crate::within). Poll it on one thread.
pub async fn wait_for_app_id() -> &'static str {
    poll_fn(|cx| {
        let mut waiting = WAITING.lock().unwrap_or_else(PoisonError::into_inner);
        // Checked under the lock, which `set_app_id` takes after it set the id. No wake is lost
        // between.
        if let Some(id) = app_id() {
            return Poll::Ready(id);
        }
        if !waiting.iter().any(|waker| waker.will_wake(cx.waker())) {
            waiting.push(cx.waker().clone());
        }
        Poll::Pending
    })
    .await
}

fn is_app_id(id: &str) -> bool {
    let is_part = |part: &str| {
        let bytes = part.as_bytes();
        let is_taken = |byte: &u8| byte.is_ascii_alphanumeric() || b"_-".contains(byte);
        bytes.first().is_some_and(|first| !first.is_ascii_digit()) && bytes.iter().all(is_taken)
    };
    id.len() <= MAX_APP_ID_BYTES && id.contains('.') && id.split('.').all(is_part)
}

/// Tells the portal the app's id for `connection`. Without an id it sends nothing.
///
/// [`connect`](crate::connect) does this before any other call. A half that keeps a connection
/// repeats it before each use: a portal that restarted no longer knows the connection and would
/// take the app for another one.
///
/// It waits for the answer, for at most 1,000 ms, since a portal may handle a call sent behind it
/// first (1.19.4 and 1.20.0). Errors are ignored: a second registration on one connection is
/// answered with one, and a portal without a registry or without a `.desktop` file for the id goes
/// on with the id it found itself.
pub async fn register(connection: &Connection) {
    let _ = register_as(app_id(), connection, &Clock::default()).await;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Registration {
    /// Its registry answered: it took the id, or keeps the one it found itself.
    Answered,
    /// It has no registry (before 1.19.4) and goes by the program's systemd unit. One app can then
    /// have two ids: started from the desktop it has its own, started from a terminal or by the bus
    /// it has none.
    NoRegistry,
    /// The app has no id to tell.
    NotTold,
    /// No answer in time, or the portal left. A post could now be filed under another app's id,
    /// where no removal reaches it.
    Unanswered,
    /// Any other error: no portal is there, or it did not start.
    Failed,
}

const NO_REGISTRY: [&str; 3] = [
    "org.freedesktop.DBus.Error.UnknownMethod",
    "org.freedesktop.DBus.Error.UnknownInterface",
    "org.freedesktop.DBus.Error.UnknownObject",
];

const PORTAL_ERROR: &str = "org.freedesktop.portal.Error.";

pub(crate) async fn register_as(
    id: Option<&str>,
    connection: &Connection,
    clock: &Clock,
) -> Registration {
    let Some(id) = id else {
        return Registration::NotTold;
    };
    let register = async {
        let options = HashMap::<&str, Variant<'_>>::new();
        let answer = connection
            .call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(REGISTRY),
                "Register",
                &(id, options),
            )
            .await;
        match answer {
            Ok(_) => Registration::Answered,
            Err(error) => match error_name(&error).as_deref() {
                Some(NO_REPLY) => Registration::Unanswered,
                Some(name) if NO_REGISTRY.contains(&name) => Registration::NoRegistry,
                Some(name) if name.starts_with(PORTAL_ERROR) => Registration::Answered,
                _ => Registration::Failed,
            },
        }
    };
    let answered = clock
        .within(MAX_REGISTER_MS, register.or(drive(connection)))
        .await;
    answered.unwrap_or(Registration::Unanswered)
}

#[cfg(test)]
mod tests;
