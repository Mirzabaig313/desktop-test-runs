use std::fmt;

use framebind_core::plugin::PluginError;

use crate::wire::{self, ErrorCode};

/// Why a call of the store failed. **No error deletes anything, and none leads to a weaker store.**
/// The `Display` texts are fixed: they hold no name, no byte of a secret and no text of the system.
///
/// ```
/// use framebind_plugin_secure_store::SecureStoreError;
///
/// /// What the app does when it could not read its token.
/// enum Next {
///     TryAgainLater,
///     SignInAgain,
///     AskForAnUpdate,
///     /// The code is wrong, or the app or its platform half is not set up.
///     Report,
/// }
///
/// fn next_step(error: SecureStoreError) -> Next {
///     match error {
///         SecureStoreError::Unavailable
///         | SecureStoreError::Locked
///         | SecureStoreError::Busy
///         | SecureStoreError::Io
///         | SecureStoreError::TimedOut => Next::TryAgainLater,
///         // The stored secret stays where it is. What has no other copy is not overwritten.
///         SecureStoreError::KeyLost | SecureStoreError::Corrupt => Next::SignInAgain,
///         SecureStoreError::UnknownVersion => Next::AskForAnUpdate,
///         _ => Next::Report,
///     }
/// }
/// # let _ = next_step(SecureStoreError::Locked);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SecureStoreError {
    /// The name is empty, longer than [`MAX_NAME_BYTES`](crate::MAX_NAME_BYTES), starts with a dot,
    /// or has a character other than `a` to `z`, `0` to `9`, `.`, `_` and `-`.
    BadName,
    /// The secret has no bytes. Call `delete` to store "no secret".
    Empty,
    /// The secret is over [`MAX_SECRET_BYTES`](crate::MAX_SECRET_BYTES). Encrypt the data, keep it
    /// in a file, and keep the key here.
    TooLarge,
    /// The app keeps [`MAX_SECRETS`](crate::MAX_SECRETS) names already, and this one is new. Delete
    /// one that is no longer needed.
    Full,
    /// A secret is stored, and the key that protects it is gone. Ask the user again, and do not
    /// overwrite a secret that has no other copy: a restored password or profile can make it
    /// readable again.
    ///
    /// No **put** of this version answers it. It is for a key in a PC's security chip, which this
    /// version does not use. An app that gets it from a put deletes only the names whose values it
    /// can get again, and stores again. `clear` would take everything.
    KeyLost,
    /// A secret is stored, and was changed or damaged. Treat it as
    /// [`KeyLost`](SecureStoreError::KeyLost) from a get.
    Corrupt,
    /// There is no store here, or not now for a reason the system does not name; or no platform
    /// half is registered, the two halves do not understand each other, or the half failed.
    ///
    /// The secret may be fine. Try again later. If it lasts, let the user sign in without the
    /// stored secret, and make no new key for old data.
    Unavailable,
    /// The store's files could not be read or written. After a put either the old secret or the new
    /// one can be there. Treat it as [`Unavailable`](SecureStoreError::Unavailable).
    Io,
    /// On a Mac, the app is not signed with a provisioning profile, so it has no keychain. Only the
    /// developer can change that.
    NotSigned,
    /// The store was made with [`app_only`](crate::SecureStore::app_only), and this platform cannot
    /// keep other programs of the user out. The app keeps nothing here.
    TooWeak,
    /// The store was made with [`in_hardware`](crate::SecureStore::in_hardware), and no hardware of
    /// this device can hold the key. Keep the secret with a store that asks for less, or keep
    /// nothing and ask for the password.
    NoHardware,
    /// The store is there and locked now: the phone, or the user's keyring. On Linux
    /// [`SecureStore::unlock`](crate::SecureStore::unlock) asks the user. Elsewhere try again
    /// later; if it lasts, treat it as [`Unavailable`](SecureStoreError::Unavailable).
    Locked,
    /// The user closed the system's window without unlocking the store. Go on without the secret,
    /// and do not ask again unprompted.
    ///
    /// From a **put** on Linux: also a secret that the user's keyring does not take. The old one is
    /// still there. The desktop half's docs say which.
    Refused,
    /// A newer version of the app stored this secret, in a form that this version does not know. A
    /// put does not replace it. Ask the user to update the app, and make no new key for old data.
    /// `delete` gives the secret up.
    UnknownVersion,
    /// An earlier call still runs, for example one that ran out of time or was cancelled, or a
    /// queue on the way was full. Try again later. A store that hangs answers this until the app is
    /// started again, to `delete` and `clear` too, so a sign-out has to try again.
    Busy,
    /// The answer did not come within [`CALL_DEADLINE_MS`](crate::CALL_DEADLINE_MS). The call may
    /// still have done its work: a put may have stored.
    TimedOut,
    /// The caller's token was cancelled. The call may still have done its work.
    Cancelled,
    /// The app is closing. The call may have done its work; one that still waited behind another
    /// call never ran, so make a put, a `delete` or a `clear` again at the next start.
    Closed,
}

impl SecureStoreError {
    /// Whether a [`put`](crate::SecureStore::put) that failed with this error can have stored its
    /// secret all the same. With `false` the old secret, or none, is there as before.
    ///
    /// An app that notes which secrets it has takes the note back only after `false`. After `true`
    /// it reads the secret, or puts it again.
    ///
    /// ```
    /// use framebind_plugin_secure_store::SecureStoreError;
    ///
    /// assert!(SecureStoreError::TimedOut.may_have_stored());
    /// assert!(!SecureStoreError::Locked.may_have_stored());
    /// ```
    #[must_use]
    pub const fn may_have_stored(self) -> bool {
        // No `_` arm: a new error has to be judged here.
        match self {
            SecureStoreError::Unavailable
            | SecureStoreError::Io
            | SecureStoreError::TimedOut
            | SecureStoreError::Cancelled
            | SecureStoreError::Closed => true,
            SecureStoreError::BadName
            | SecureStoreError::Empty
            | SecureStoreError::TooLarge
            | SecureStoreError::Full
            | SecureStoreError::KeyLost
            | SecureStoreError::Corrupt
            | SecureStoreError::NotSigned
            | SecureStoreError::TooWeak
            | SecureStoreError::NoHardware
            | SecureStoreError::Locked
            | SecureStoreError::Refused
            | SecureStoreError::UnknownVersion
            | SecureStoreError::Busy => false,
        }
    }

    /// Reads only the code of a platform half's answer, never its message. The channel's own
    /// `TooLarge` is about the message, and only a put's holds something of the app's.
    pub(crate) fn from_plugin(method: u32, error: PluginError) -> SecureStoreError {
        match error {
            PluginError::Plugin { code, .. } => {
                ErrorCode::from_number(code).map_or(SecureStoreError::Unavailable, Self::from)
            }
            PluginError::TooLarge if method == wire::PUT => SecureStoreError::TooLarge,
            PluginError::Busy => SecureStoreError::Busy,
            PluginError::Cancelled => SecureStoreError::Cancelled,
            PluginError::TimedOut => SecureStoreError::TimedOut,
            PluginError::HostGone => SecureStoreError::Closed,
            // No half, one that does not know the method or the message, or an error that a later
            // version of core adds.
            _ => SecureStoreError::Unavailable,
        }
    }

    pub(crate) const fn sentence(self) -> &'static str {
        match self {
            SecureStoreError::BadName => "the name of the secret is refused",
            SecureStoreError::Empty => "the secret is empty",
            SecureStoreError::TooLarge => "the secret is too large",
            SecureStoreError::Full => "the secure store is full",
            SecureStoreError::KeyLost => "the key of the stored secret is gone",
            SecureStoreError::Corrupt => "the stored secret is damaged",
            SecureStoreError::Unavailable => "the secure store is not available",
            SecureStoreError::Io => "the secure store could not be read or written",
            SecureStoreError::NotSigned => {
                "the app is not signed with a provisioning profile, so it has no keychain"
            }
            SecureStoreError::TooWeak => "the protection is weaker than the app asked for",
            SecureStoreError::NoHardware => "no hardware of this device can hold the key",
            SecureStoreError::Locked => "the secure store is locked",
            SecureStoreError::Refused => "the user did not unlock the secure store",
            SecureStoreError::UnknownVersion => "a newer version of the app stored the secret",
            SecureStoreError::Busy => "an earlier call of the secure store still runs",
            SecureStoreError::TimedOut => "the secure store did not answer in time",
            SecureStoreError::Cancelled => "the call of the secure store was cancelled",
            SecureStoreError::Closed => "the app is closing",
        }
    }
}

impl From<ErrorCode> for SecureStoreError {
    fn from(code: ErrorCode) -> SecureStoreError {
        match code {
            ErrorCode::BadName => SecureStoreError::BadName,
            ErrorCode::Empty => SecureStoreError::Empty,
            ErrorCode::TooLarge => SecureStoreError::TooLarge,
            ErrorCode::Full => SecureStoreError::Full,
            ErrorCode::KeyLost => SecureStoreError::KeyLost,
            ErrorCode::Corrupt => SecureStoreError::Corrupt,
            ErrorCode::Unavailable => SecureStoreError::Unavailable,
            ErrorCode::Io => SecureStoreError::Io,
            ErrorCode::NotSigned => SecureStoreError::NotSigned,
            ErrorCode::TooWeak => SecureStoreError::TooWeak,
            ErrorCode::NoHardware => SecureStoreError::NoHardware,
            ErrorCode::Locked => SecureStoreError::Locked,
            ErrorCode::Refused => SecureStoreError::Refused,
            ErrorCode::UnknownVersion => SecureStoreError::UnknownVersion,
            ErrorCode::Busy => SecureStoreError::Busy,
            ErrorCode::TimedOut => SecureStoreError::TimedOut,
            ErrorCode::Cancelled => SecureStoreError::Cancelled,
        }
    }
}

impl fmt::Display for SecureStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.sentence())
    }
}

impl std::error::Error for SecureStoreError {}
