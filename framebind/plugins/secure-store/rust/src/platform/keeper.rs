use std::fmt;

use super::{ErrorCode, KeyHolder, Strength, UnlockCancel};
use crate::secret::Secret;
use crate::security::Readers;

/// The system's store. A platform half implements it, and
/// [`SecureStoreEngine`](super::SecureStoreEngine) asks it only what has passed the checks of
/// [`platform`](super).
///
/// **Threads.** Each call runs on a thread that ends with it, so nothing can be kept on the thread,
/// such as a COM apartment. Calls run one at a time, but for [`unlock`](SecretKeeper::unlock) and
/// the questions about the strength in front of it, which run beside one other call. A call may
/// block: the engine does not wait for it past the caller's cancel, but every later call is
/// [`ErrorCode::Busy`] until it returns. A call that still runs when the app closes goes on to its
/// end, and the keeper drops on its thread.
///
/// **Two keepers in one process.** An app can make a second half while a call of the first still
/// runs, for example when an iPhone's scene ends and comes back. The engines over one type of
/// keeper take turns, but an `unlock` can run beside a call of another keeper. So a lock over what
/// an `unlock` shares with other calls has to be a `static`, not a field.
///
/// **Names.** A name is not safe as a file name: on Windows `a.` is the file `a`, and `nul` is a
/// device.
///
/// **Errors.** A keeper deletes nothing because of an error, and never stores or reads in a weaker
/// way than it was asked.
///
/// **Secrets.** A keeper wipes every copy it makes. A panic is caught and is
/// [`ErrorCode::Unavailable`], but its message goes to the standard error output, so it must hold
/// no name, no value and no text of the system.
pub trait SecretKeeper: Send + Sync + 'static {
    /// Who can read what the store keeps. It is fixed for the half and asks the system nothing.
    fn readers(&self) -> Readers;

    /// Whether hardware here can hold the key. Asked only for a store that needs it.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::Unavailable`] for hardware that is there and not ready, and whenever there is a
    /// doubt.
    fn has_hardware(&self) -> Result<Hardware, ErrorCode>;

    /// What holds the key, for a store that asks for `strength`. It makes no key and tries none.
    ///
    /// # Errors
    ///
    /// The system did not say.
    fn security(&self, strength: Strength) -> Result<KeyHolder, ErrorCode>;

    /// What a put under `name` would find. It opens nothing.
    ///
    /// # Errors
    ///
    /// It could not look. A put then stores nothing.
    fn look(&self, name: &str) -> Result<Kept, ErrorCode>;

    /// How many names are kept, those of an unknown version included. Asked only for a put of a new
    /// name.
    ///
    /// # Errors
    ///
    /// It could not count. A put then stores nothing.
    fn count(&self) -> Result<usize, ErrorCode>;

    /// Keeps `secret` under `name`, protected the way `strength` asks for, whatever protected the
    /// old one. A process that dies inside it leaves the old secret or the new one.
    ///
    /// It checks again what only it can know: it leaves a secret of an unknown version that came
    /// since [`look`](SecretKeeper::look), and removes a key that it just made and that is too
    /// weak.
    ///
    /// # Errors
    ///
    /// The secret was not stored and the old one is still there. With [`ErrorCode::Io`],
    /// [`ErrorCode::TimedOut`] and [`ErrorCode::Unavailable`] it can be either.
    fn put(&self, name: &str, secret: &Secret, strength: Strength) -> Result<(), ErrorCode>;

    /// The secret under `name`, or `None` when there is none. It makes no key.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::TooWeak`], before it opens the secret, when that is kept in a weaker way than
    /// `strength` asks for. A secret that is there and cannot be read is an error, never `None`.
    fn get(&self, name: &str, strength: Strength) -> Result<Option<FoundSecret>, ErrorCode>;

    /// Deletes the secret under `name`, of whatever strength and version, and returns whether it
    /// was there.
    ///
    /// # Errors
    ///
    /// The secret may still be there.
    fn delete(&self, name: &str) -> Result<bool, ErrorCode>;

    /// Deletes every secret of the app, of whatever strength and version.
    ///
    /// # Errors
    ///
    /// Some may still be there.
    fn clear(&self) -> Result<(), ErrorCode>;

    /// Makes the store ready for `strength`, and may show the system's window. It waits for the
    /// user with no deadline, on a thread of its own, beside at most one other call. On a cancel it
    /// closes the window and returns as soon as it can; what it returns then reaches nobody.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::Refused`] when the user closed the window.
    fn unlock(&self, strength: Strength, cancel: &UnlockCancel) -> Result<(), ErrorCode>;
}

/// What a put would find under a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kept {
    /// Nothing: the name is new.
    Nothing,
    /// A secret, which a put replaces, whatever protects it and even when it is damaged.
    Secret,
    /// A secret in a form that a newer version of the app wrote. A put leaves it alone.
    UnknownVersion,
}

/// Whether hardware can hold the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Hardware {
    /// It is here, even when its key is not made yet.
    Here,
    /// None of this device can, for certain. The app may then choose a weaker store, so a doubt is
    /// [`ErrorCode::Unavailable`] and never this.
    CertainlyNone,
}

/// What protects a secret that a get found, whatever the store asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum KeptIn {
    /// Hardware holds its key.
    Hardware,
    /// Anything less. Where the system does not say, a keeper answers a get that asks for hardware
    /// with [`ErrorCode::Unavailable`], and any other get with this.
    Software,
}

/// What a get found.
pub struct FoundSecret {
    secret: Secret,
    kept_in: KeptIn,
}

impl FoundSecret {
    /// `kept_in` is read off the secret that was found, never off the question: the engine compares
    /// it with what the store asked for.
    pub fn new(secret: Secret, kept_in: KeptIn) -> FoundSecret {
        FoundSecret { secret, kept_in }
    }

    /// The secret.
    pub fn secret(&self) -> &Secret {
        &self.secret
    }

    /// What protects it.
    pub fn kept_in(&self) -> KeptIn {
        self.kept_in
    }
}

impl fmt::Debug for FoundSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FoundSecret")
            .field("secret", &self.secret)
            .field("kept_in", &self.kept_in)
            .finish()
    }
}
