//! The system's store, as the engine asks it.

use std::fmt;

use super::{ErrorCode, KeyHolder, Strength, UnlockCancel};
use crate::secret::Secret;
use crate::security::Readers;

/// The system's store. A platform half implements it, and
/// [`SecureStoreEngine`](super::SecureStoreEngine) asks it only what has passed the checks of
/// [`platform`](super): a name that keeps the rule, a secret of 1 to
/// [`MAX_SECRET_BYTES`](crate::MAX_SECRET_BYTES) bytes, a strength it said it has.
///
/// **Threads.** Each call runs on a thread that ends with it, so a keeper keeps nothing on the
/// thread (a COM apartment on Windows) from one call to the next. The calls run one at a time, in
/// order, but for [`unlock`](SecretKeeper::unlock) and the questions about the strength in front of
/// it, which run beside one other call. A call may block, since the engine never waits for it past
/// the caller's cancel; from then until it returns, every later call is [`ErrorCode::Busy`]. After
/// the app closed, a call that still runs goes on to its end, and the keeper drops on its thread.
///
/// **Two keepers in one process.** An app can make a second half while a call of the first still
/// runs: on an iPhone the scene can end and come back. The engines over one type of keeper take
/// turns, so a call never runs beside a call of another keeper. An `unlock` can: beside a call of
/// its own keeper, and of another. So the lock over what an `unlock` shares with the other calls, a
/// rule for the first run for example, is a `static` and no field.
///
/// **Names.** A name is never used bare as the name of a file: on Windows `a.` is the file `a`, and
/// `nul` is a device.
///
/// **Errors.** An error is the call's answer. A keeper deletes nothing because of one, and never
/// stores or reads in a weaker way than it was asked.
///
/// **Secrets.** A keeper wipes every copy it makes. A panic is caught and is
/// [`ErrorCode::Unavailable`], but its message goes to the standard error output: it holds no name,
/// no value and no text of the system.
pub trait SecretKeeper: Send + Sync + 'static {
    /// Who can read what the store keeps. It is fixed for the half and asks the system nothing.
    fn readers(&self) -> Readers;

    /// Whether hardware here can hold the key; asked only for a store that asks for it.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::Unavailable`] for hardware that is there and not ready, and for every answer
    /// that leaves a doubt.
    fn has_hardware(&self) -> Result<Hardware, ErrorCode>;

    /// What holds the key, for a store that asks for `strength`. It makes no key and tries none.
    /// Who can read the store is for [`readers`](SecretKeeper::readers) alone to say.
    ///
    /// # Errors
    ///
    /// The system did not say.
    fn security(&self, strength: Strength) -> Result<KeyHolder, ErrorCode>;

    /// What a put under `name` would find. It opens nothing.
    ///
    /// # Errors
    ///
    /// It could not look: a put then stores nothing.
    fn look(&self, name: &str) -> Result<Kept, ErrorCode>;

    /// How many names are kept, those of an unknown version too. Asked only for a put of a new
    /// name.
    ///
    /// # Errors
    ///
    /// It could not count: a put then stores nothing.
    fn count(&self) -> Result<usize, ErrorCode>;

    /// Keeps `secret` under `name`, protected the way `strength` asks for, whatever protected the
    /// old one. A process that dies inside it leaves the old secret or the new one.
    ///
    /// It judges once more what it alone can know: a secret of an unknown version that came since
    /// [`look`](SecretKeeper::look) stays, and a key that it just made and that is too weak goes
    /// again.
    ///
    /// # Errors
    ///
    /// The secret was not stored and the old one is still there; with [`ErrorCode::Io`],
    /// [`ErrorCode::TimedOut`] and [`ErrorCode::Unavailable`] it can be either.
    fn put(&self, name: &str, secret: &Secret, strength: Strength) -> Result<(), ErrorCode>;

    /// The secret under `name`, or `None` when there is none. It makes no key. After a `None` the
    /// engine asks [`look`](SecretKeeper::look), and answers an error where that finds something.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::TooWeak`] as soon as it sees that the secret is kept in a weaker way than
    /// `strength` asks for, before it opens it. A secret that is there and cannot be read is an
    /// error and never `None`.
    fn get(&self, name: &str, strength: Strength) -> Result<Option<FoundSecret>, ErrorCode>;

    /// Deletes the secret under `name`, of whatever strength and version; whether it was there.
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

    /// Makes the store ready for a store that asks for `strength`, and may show the system's
    /// window. It waits for the user with no deadline, on a thread of its own, and allows for one
    /// other call beside it. It asks `cancel` or gives it a hook, closes the window on a cancel,
    /// and then returns as soon as it can; what it returns then reaches nobody.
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
    /// A secret, which a put replaces, whatever protects it and also when it is damaged.
    Secret,
    /// A secret in a form that a newer version of the app wrote. A put leaves it alone.
    UnknownVersion,
}

/// Whether hardware can hold the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Hardware {
    /// It is here, also when its key is not made.
    Here,
    /// It is certain that none of this device can. The app may then choose a weaker store, so a
    /// doubt is [`ErrorCode::Unavailable`] and never this.
    CertainlyNone,
}

/// What protects one secret that a get found, whatever the store asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum KeptIn {
    /// Hardware holds its key.
    Hardware,
    /// Anything less. Where the system does not say, a get that asks for hardware is
    /// [`ErrorCode::Unavailable`], which the keeper answers itself, and any other get says this.
    Software,
}

/// What a get found.
pub struct FoundSecret {
    secret: Secret,
    kept_in: KeptIn,
}

impl FoundSecret {
    /// The engine compares `kept_in` with what the store asked for, so it is read off the secret
    /// that was found and never off the question.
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

/// The secret's length alone.
impl fmt::Debug for FoundSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FoundSecret")
            .field("secret", &self.secret)
            .field("kept_in", &self.kept_in)
            .finish()
    }
}
