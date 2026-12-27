//! The app's id, by which the portal and the desktop know the program.
//!
//! The portal takes the id of a program outside a sandbox from the systemd unit it runs in, which
//! has none when a terminal started it. The registry lets the program name itself, for one
//! connection (`xdg-desktop-portal` 1.19.4 and later).

use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::task::{Poll, Waker};

use futures_lite::FutureExt;
use futures_lite::future::poll_fn;
use zbus::Connection;
use zbus::zvariant::Value;

use crate::connection::{NO_REPLY, PORTAL, PORTAL_PATH, drive, within};

/// The longest app id, in bytes: with `.desktop` behind it, a file name of 255 bytes.
pub const MAX_APP_ID_BYTES: usize = 247;

const REGISTRY: &str = "org.freedesktop.host.portal.Registry";

/// The longest [`register`] waits for the portal, in milliseconds. It also starts one that does not
/// run.
const MAX_REGISTER_MS: u32 = 1_000;

static APP_ID: OnceLock<String> = OnceLock::new();

/// Who waits in [`wait_for_app_id`], one for each thread that does.
static WAITING: Mutex<Vec<Waker>> = Mutex::new(Vec::new());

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
    let is_set = APP_ID.set(id.to_owned());
    is_set.map_err(|_| AppIdError::AlreadySet)?;
    let waiting = std::mem::take(&mut *WAITING.lock().unwrap_or_else(PoisonError::into_inner));
    for waker in waiting {
        waker.wake();
    }
    Ok(())
}

/// The app's id, when the host set one.
pub fn app_id() -> Option<&'static str> {
    APP_ID.get().map(String::as_str)
}

/// The app's id, once the host set it, for a half that needs it before its first call: an app makes
/// its halves before the host sets the id.
///
/// It has no bound of its own: a caller puts it in [`within`], and polls it on one thread.
pub async fn wait_for_app_id() -> &'static str {
    poll_fn(|cx| {
        let mut waiting = WAITING.lock().unwrap_or_else(PoisonError::into_inner);
        // Looked at under the lock, which `set_app_id` takes after it set the id.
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

/// Tells the portal the app's id for `connection`; without one it sends nothing.
///
/// [`connect`](crate::connect) does this before any other call. A half that keeps a connection does
/// it again before each use: a portal that restarted knows the connection no more, and would take
/// the app for another one. It waits for the answer, for at most 1,000 ms, since a portal may carry
/// a call behind it out first (1.19.4 and 1.20.0). An error changes nothing: "registered too late"
/// is the usual one of a second time, and a portal that has no registry, no `.desktop` file for the
/// id, or a sandboxed app goes on with the id it found itself.
pub async fn register(connection: &Connection) {
    let _ = register_as(app_id(), connection).await;
}

/// What a portal made of the app's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Registration {
    /// It answered from its registry: it took the id, or goes by the one it found itself.
    Answered,
    /// It has no registry, as before 1.19.4. It goes by the systemd unit that the program runs in,
    /// so one app can have two ids: what the desktop started has the app's, and what a terminal or
    /// the bus started has none.
    NoRegistry,
    /// It was told nothing, since the app has no id.
    NotTold,
    /// It gave no answer in time, or left without one. What is posted then can come under another
    /// app's id, where no removal reaches it.
    Unanswered,
    /// Another error of the bus's: no portal is there, or none started.
    Failed,
}

/// The errors for a call of an interface that the portal does not have.
const NO_REGISTRY: [&str; 3] = [
    "org.freedesktop.DBus.Error.UnknownMethod",
    "org.freedesktop.DBus.Error.UnknownInterface",
    "org.freedesktop.DBus.Error.UnknownObject",
];

/// How the errors of the portal's own start.
const PORTAL_ERROR: &str = "org.freedesktop.portal.Error.";

/// [`register`] with the app id `id`, and what came of it.
pub(crate) async fn register_as(id: Option<&str>, connection: &Connection) -> Registration {
    let Some(id) = id else {
        return Registration::NotTold;
    };
    let register = async {
        let options = HashMap::<&str, Value<'_>>::new();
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
            Err(zbus::Error::MethodError(name, _, _)) => match name.as_str() {
                NO_REPLY => Registration::Unanswered,
                name if NO_REGISTRY.contains(&name) => Registration::NoRegistry,
                name if name.starts_with(PORTAL_ERROR) => Registration::Answered,
                _ => Registration::Failed,
            },
            Err(_) => Registration::Failed,
        }
    };
    let answered = within(MAX_REGISTER_MS, register.or(drive(connection))).await;
    answered.unwrap_or(Registration::Unanswered)
}

#[cfg(test)]
mod tests;
