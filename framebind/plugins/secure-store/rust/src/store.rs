//! The store, as an app uses it.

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
/// `Clone`, `Send` and `Sync`: an app makes its stores once, where it builds its root, and hands
/// clones to its worker threads, where every call runs. Making one sends nothing. Two stores of one
/// app hold the same names; they differ in what they accept.
///
/// There is no `new`, since a store with no named strength would be a weak one that nobody chose:
///
/// ```compile_fail,E0599
/// use framebind_plugin_secure_store::SecureStore;
///
/// let store = SecureStore::new();
/// ```
///
/// # Every call
///
/// It parks its thread until the answer, [`CALL_DEADLINE_MS`], the cancel of its token or the end
/// of the app, and asks the user nothing; [`unlock`](SecureStore::unlock) alone does, and has no
/// deadline. A call that ran out of time or was cancelled may still have done its work, and until
/// the system has ended it the next call is [`Busy`](SecureStoreError::Busy).
///
/// Make no call while the app builds its first screen: nothing can answer it then, and it is
/// [`Unavailable`](SecureStoreError::Unavailable). A thread that the build starts waits for a first
/// message from the UI thread.
///
/// # Panics
///
/// In debug builds every call panics on the UI thread, which never waits for another thread.
#[derive(Clone)]
pub struct SecureStore {
    channel: BlockingChannel,
    strength: Strength,
}

impl SecureStore {
    /// UI thread, inside the runtime: a store that no other program of the user can read.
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

    /// UI thread, inside the runtime: a store with whatever protection the platform has. On Windows
    /// and Linux any program that the user runs can read and replace its secrets.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
    pub fn any_strength() -> SecureStore {
        SecureStore::of(Strength::any_strength())
    }

    /// The same store, and its key is held by hardware, so a copy of the data is worth nothing on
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

    /// Worker thread: keeps `secret` under `name`, in place of what is there, protected the way
    /// this store asks for.
    ///
    /// # Errors
    ///
    /// [`BadName`](SecureStoreError::BadName), [`Empty`](SecureStoreError::Empty) and
    /// [`TooLarge`](SecureStoreError::TooLarge) before anything is sent. A store that is too
    /// weak is refused before anything is stored. Every other [`SecureStoreError`] as its doc says.
    /// The old secret stays after each but [`Io`](SecureStoreError::Io),
    /// [`TimedOut`](SecureStoreError::TimedOut), [`Cancelled`](SecureStoreError::Cancelled),
    /// [`Closed`](SecureStoreError::Closed) and [`Unavailable`](SecureStoreError::Unavailable),
    /// after which either can be there.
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

    /// Worker thread: the secret under `name`, or `None` when there is none.
    ///
    /// An app that has data which needs the secret reads `None` as a lost key and not as a first
    /// start. On Windows and Linux what this returns is input from outside (the crate's docs).
    ///
    /// # Errors
    ///
    /// Every [`SecureStoreError`] as its doc says; [`TooWeak`](SecureStoreError::TooWeak) also for
    /// a secret that is kept in a weaker way than this store asks for. Nothing is deleted.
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

    /// Worker thread: deletes the secret under `name`, and returns whether it was there. It works
    /// in every store, however weak.
    ///
    /// # Errors
    ///
    /// Every [`SecureStoreError`] as its doc says, but never one about the strength.
    pub fn delete(&self, name: &str, cancel: &CancelToken) -> Result<bool, SecureStoreError> {
        check_name(name)?;
        let reply = self.call(wire::DELETE, request::delete(name), cancel)?;
        reply::read_deleted(&reply).map_err(not_understood)
    }

    /// Worker thread: deletes every secret of the app, whatever store put it there. It works in
    /// every store, however weak. After an error some secrets can be left; call it again.
    ///
    /// # Errors
    ///
    /// Every [`SecureStoreError`] as its doc says, but never one about the strength.
    pub fn clear(&self, cancel: &CancelToken) -> Result<(), SecureStoreError> {
        let reply = self.call(wire::CLEAR, request::clear(), cancel)?;
        reply::read_empty(&reply).map_err(not_understood)
    }

    /// Worker thread: who can read the secrets, and what holds their key. On Windows the answer
    /// depends on what this store asks for.
    ///
    /// It reports and does not promise: whether a put passes, the put says.
    ///
    /// # Errors
    ///
    /// Every [`SecureStoreError`] as its doc says, but never one about the strength.
    pub fn security(&self, cancel: &CancelToken) -> Result<StoreSecurity, SecureStoreError> {
        let request = request::security(self.switches());
        let reply = self.call(wire::SECURITY, request, cancel)?;
        reply::read_security(&reply).map_err(not_understood)
    }

    /// Worker thread: makes the store ready, and is the one call that may show the system's window.
    /// It waits for the user with no deadline, until `cancel` or the end of the app, so give it a
    /// token that the app cancels. Other calls run meanwhile.
    ///
    /// On Linux it opens the user's keyring. On Windows with `in_hardware()` it makes the chip's
    /// key where there is none, which can take a minute. Elsewhere it shows nothing and says
    /// whether the store answers the app.
    ///
    /// **`Ok` is no promise that the next `get` works.** On a locked iPhone it does not say whether
    /// the store can be used: it can be `Ok` while a `get` is
    /// [`Locked`](SecureStoreError::Locked). So an app does not try the two in turn: after a
    /// `Locked` elsewhere than on Linux it waits until the user is back in the app.
    ///
    /// A store that is too weak is refused before a window shows.
    ///
    /// # Errors
    ///
    /// [`Refused`](SecureStoreError::Refused) when the user closed the window,
    /// [`Busy`](SecureStoreError::Busy) while another `unlock` waits, and every other
    /// [`SecureStoreError`] as its doc says.
    pub fn unlock(&self, cancel: &CancelToken) -> Result<(), SecureStoreError> {
        let request = request::unlock(self.switches());
        let reply = self.call(wire::UNLOCK, request, cancel)?;
        reply::read_empty(&reply).map_err(not_understood)
    }

    fn switches(&self) -> Switches {
        Switches::of(self.strength)
    }

    /// Sends one request and waits for its reply.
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

/// The channel's name and what the store asks for.
impl fmt::Debug for SecureStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecureStore")
            .field("channel", &CHANNEL.name())
            .field("strength", &self.strength)
            .finish()
    }
}

/// How long a call of `method` waits. For `UNLOCK` that is longer than any `Instant` can add, which
/// the channel reads as no deadline.
pub(crate) fn wait_of(method: u32) -> Duration {
    if method == wire::UNLOCK {
        Duration::MAX
    } else {
        Duration::from_millis(CALL_DEADLINE_MS.into())
    }
}

/// The two halves do not understand each other.
fn not_understood(_: Malformed) -> SecureStoreError {
    SecureStoreError::Unavailable
}
