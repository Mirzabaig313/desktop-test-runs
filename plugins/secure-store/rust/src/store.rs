use std::fmt;
use std::time::Duration;

use framebind_core::plugin::{BlockingChannel, CancelToken, Writer};
use zeroize::Zeroizing;

use crate::CHANNEL;
use crate::error::SecureStoreError;
use crate::limits::CALL_DEADLINE_MS;
use crate::rules::{check_name, check_secret_size};
use crate::secret::Secret;
use crate::security::StoreSecurity;
use crate::strength::Strength;
use crate::wire::{self, Malformed, Switches, reply, request};

/// The app's secrets, at the strength the app names.
///
/// Make the stores once, where the app builds its root, and hand clones to worker threads. Two
/// stores of one app hold the same names; they differ in what they accept.
///
/// There is no `new`: an app has to name the strength it accepts.
///
/// ```compile_fail,E0599
/// use framebind_plugin_secure_store::SecureStore;
///
/// let store = SecureStore::new();
/// ```
///
/// Every call but [`unlock`](SecureStore::unlock) asks the user nothing. It blocks its thread until
/// the answer, [`CALL_DEADLINE_MS`], the cancel of its token or the end of the app. A call that ran
/// out of time or was cancelled may still have done its work, and until the system has ended it the
/// next call is [`Busy`](SecureStoreError::Busy).
///
/// Make no call while the app builds its first screen: nothing can answer it then, and it is
/// [`Unavailable`](SecureStoreError::Unavailable). A thread that the build starts waits for a first
/// message from the UI thread.
///
/// # Panics
///
/// In debug builds every call panics on the UI thread, which must not wait for another thread.
#[derive(Clone)]
pub struct SecureStore {
    channel: BlockingChannel,
    strength: Strength,
}

impl SecureStore {
    /// A store that no other program of the user can read. Call it on the UI thread, inside the
    /// runtime.
    ///
    /// **It stores nothing on Windows and Linux,** where every put and get is
    /// [`TooWeak`](SecureStoreError::TooWeak).
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
    pub fn app_only() -> SecureStore {
        SecureStore::of(Strength::app_only())
    }

    /// A store with whatever protection the platform has. Call it on the UI thread, inside the
    /// runtime.
    ///
    /// On Windows and Linux any program that the user runs can read and replace its secrets.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
    pub fn any_strength() -> SecureStore {
        SecureStore::of(Strength::any_strength())
    }

    /// The same store, with its key held by hardware, so a copy of the data is worth nothing on
    /// another device. Where no hardware can hold it, a put and a get are
    /// [`NoHardware`](SecureStoreError::NoHardware).
    ///
    /// It does not keep other programs of the user out; [`app_only`](SecureStore::app_only) does.
    #[must_use]
    pub fn in_hardware(self) -> SecureStore {
        SecureStore {
            strength: self.strength.in_hardware(),
            ..self
        }
    }

    fn of(strength: Strength) -> SecureStore {
        SecureStore {
            channel: CHANNEL.blocking(),
            strength,
        }
    }

    /// Keeps `secret` under `name`, replacing what is there. Call it on a worker thread.
    ///
    /// # Errors
    ///
    /// [`BadName`](SecureStoreError::BadName), [`Empty`](SecureStoreError::Empty) and
    /// [`TooLarge`](SecureStoreError::TooLarge) before anything is sent. A store that is too weak
    /// is refused before anything is stored.
    ///
    /// The old secret stays after every error but [`Io`](SecureStoreError::Io),
    /// [`TimedOut`](SecureStoreError::TimedOut), [`Cancelled`](SecureStoreError::Cancelled),
    /// [`Closed`](SecureStoreError::Closed) and [`Unavailable`](SecureStoreError::Unavailable),
    /// after which either can be there. [`SecureStoreError::may_have_stored`] tells the two apart.
    pub fn put(
        &self,
        name: &str,
        secret: &[u8],
        cancel: &CancelToken,
    ) -> Result<(), SecureStoreError> {
        check_name(name)?;
        check_secret_size(secret.len())?;
        let request = request::put(self.switches(), name, secret);
        let reply = self.call(wire::PUT, request, cancel)?;
        reply::read_empty(&reply).map_err(not_understood)
    }

    /// The secret under `name`, or `None` when there is none. Call it on a worker thread.
    ///
    /// If the app has data that needs the secret, `None` means a lost key, not a first start. On
    /// Windows and Linux the result is untrusted input: see the [crate docs](crate).
    ///
    /// # Errors
    ///
    /// See [`SecureStoreError`]. Nothing is deleted.
    pub fn get(
        &self,
        name: &str,
        cancel: &CancelToken,
    ) -> Result<Option<Secret>, SecureStoreError> {
        check_name(name)?;
        let request = request::get(self.switches(), name);
        let reply = self.call(wire::GET, request, cancel)?;
        reply::read_found(reply).map_err(not_understood)
    }

    /// Deletes the secret under `name`, and returns whether it was there. It works in every store,
    /// however weak. Call it on a worker thread.
    ///
    /// # Errors
    ///
    /// See [`SecureStoreError`]; never one about the strength.
    pub fn delete(&self, name: &str, cancel: &CancelToken) -> Result<bool, SecureStoreError> {
        check_name(name)?;
        let reply = self.call(wire::DELETE, request::delete(name), cancel)?;
        reply::read_deleted(&reply).map_err(not_understood)
    }

    /// Deletes every secret of the app, whichever store put it there. It works in every store,
    /// however weak. Call it on a worker thread.
    ///
    /// # Errors
    ///
    /// See [`SecureStoreError`]; never one about the strength. Some secrets can be left: call it
    /// again.
    pub fn clear(&self, cancel: &CancelToken) -> Result<(), SecureStoreError> {
        let reply = self.call(wire::CLEAR, request::clear(), cancel)?;
        reply::read_empty(&reply).map_err(not_understood)
    }

    /// Who can read the secrets, and what holds their key. Call it on a worker thread.
    ///
    /// It is a report, not a promise: only a put tells whether a put passes.
    ///
    /// # Errors
    ///
    /// See [`SecureStoreError`]; never one about the strength.
    pub fn security(&self, cancel: &CancelToken) -> Result<StoreSecurity, SecureStoreError> {
        let request = request::security(self.switches());
        let reply = self.call(wire::SECURITY, request, cancel)?;
        reply::read_security(&reply).map_err(not_understood)
    }

    /// Makes the store ready. It is the one call that may show the system's window. Call it on a
    /// worker thread.
    ///
    /// It waits for the user with no deadline, until `cancel` or the end of the app. Other calls
    /// run meanwhile. On Linux it opens the user's keyring. Elsewhere it shows nothing and says
    /// whether the store answers the app.
    ///
    /// **`Ok` does not promise that the next `get` works.** On a locked iPhone it can be `Ok` while
    /// a `get` is [`Locked`](SecureStoreError::Locked), so do not call the two in a loop: after a
    /// `Locked` elsewhere than on Linux, wait until the user is back in the app.
    ///
    /// # Errors
    ///
    /// [`Refused`](SecureStoreError::Refused) when the user closed the window, and
    /// [`Busy`](SecureStoreError::Busy) while another `unlock` waits. A store that is too weak is
    /// refused before a window shows. For the rest see [`SecureStoreError`].
    pub fn unlock(&self, cancel: &CancelToken) -> Result<(), SecureStoreError> {
        let request = request::unlock(self.switches());
        let reply = self.call(wire::UNLOCK, request, cancel)?;
        reply::read_empty(&reply).map_err(not_understood)
    }

    fn switches(&self) -> Switches {
        Switches::of(self.strength)
    }

    fn call(
        &self,
        method: u32,
        request: Writer,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, SecureStoreError> {
        self.channel
            .call_with(method, request.finish(), wait_of(method), cancel)
            .map(framebind_core::plugin::Payload::into_vec)
            .map_err(|error| SecureStoreError::from_plugin(method, error))
    }
}

impl fmt::Debug for SecureStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecureStore")
            .field("channel", &CHANNEL.name())
            .field("strength", &self.strength)
            .finish()
    }
}

/// `UNLOCK` waits longer than any `Instant` can add, which the channel reads as no deadline.
pub(crate) fn wait_of(method: u32) -> Duration {
    if method == wire::UNLOCK {
        Duration::MAX
    } else {
        Duration::from_millis(CALL_DEADLINE_MS.into())
    }
}

fn not_understood(_: Malformed) -> SecureStoreError {
    SecureStoreError::Unavailable
}
