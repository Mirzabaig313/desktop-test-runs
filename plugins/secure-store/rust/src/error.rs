//! Why a call of the store did not do what it was asked. Each `Display` is a fixed sentence that
//! holds no name, no byte of a secret and no text of the system.

use std::fmt;

use framebind_core::plugin::PluginError;

use crate::wire::{self, ErrorCode};

/// Why a call of the store did not do what it was asked. **No error deletes anything, and none
/// leads to a weaker store.** Each variant says what an app does then.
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
    /// or has a character other than `a` to `z`, `0` to `9`, `.`, `_` and `-`. The app uses another
    /// name.
    BadName,
    /// The secret has no bytes. The app calls `delete` where it means "no secret".
    Empty,
    /// The secret is over [`MAX_SECRET_BYTES`](crate::MAX_SECRET_BYTES). The app encrypts the data
    /// itself, keeps it in a file, and keeps the key here.
    TooLarge,
    /// The app keeps [`MAX_SECRETS`](crate::MAX_SECRETS) names already, and this one is new. The
    /// app deletes one it no longer needs.
    Full,
    /// A secret is stored, and the key that protects it is gone. The app asks the user again, and
    /// does not overwrite a secret that has no other copy: a restored password or profile can make
    /// it readable again.
    ///
    /// From a **put**, on Windows with the security chip only: the chip's key cannot be used on
    /// this PC, and older secrets still hang on it. Back in its old PC the disk's secrets can be
    /// read again. So the app deletes only the names whose value it can get again, and stores again
    /// when none is left; a secret with no other copy stays until the user decides. It does not
    /// call `clear`, which takes everything.
    KeyLost,
    /// A secret is stored, and was changed or damaged. As [`KeyLost`](SecureStoreError::KeyLost)
    /// from a get.
    Corrupt,
    /// No store here, or not now for a reason the system does not name; or no platform half is
    /// registered, the two halves do not understand each other, or the half failed.
    ///
    /// The secret may be fine. The app tries again later, and if it lasts it lets the user sign in
    /// without the stored secret. It makes no new key for old data.
    Unavailable,
    /// The store's files could not be read or written. After a put the old secret or the new one
    /// can be there. As [`Unavailable`](SecureStoreError::Unavailable).
    Io,
    /// The app's signature gives it no keychain, on a Mac: it is not signed with a provisioning
    /// profile. The developer signs it with one; trying again changes nothing.
    NotSigned,
    /// The protection is below what the store asks for.
    ///
    /// With `app_only()`: this platform cannot do it, and the app keeps nothing. With
    /// `in_hardware()`, from a get: the secret is there and is kept in a weaker way; the app reads
    /// it with a store that asks for less and puts it again with this one.
    TooWeak,
    /// Hardware was asked for with `in_hardware()`, and none of this device can hold the key. The
    /// app decides by itself: it keeps the secret with a store that asks for less, or keeps nothing
    /// and asks for the password.
    NoHardware,
    /// The store is there and is locked now: the phone, or the user's keyring.
    /// [`SecureStore::unlock`](crate::SecureStore::unlock) asks the user on Linux; elsewhere the
    /// app tries again later. As [`Unavailable`](SecureStoreError::Unavailable) if it lasts.
    Locked,
    /// The user closed the system's window without unlocking the store. The app goes on without the
    /// secret and does not ask again by itself.
    ///
    /// From a **put**, on Linux: also a secret that the user's keyring does not take. The old one is
    /// still there. The desktop half's docs say which.
    Refused,
    /// A newer version of the app stored this secret, in a form that this version does not know. It
    /// is kept, and a put does not replace it. The app asks the user to update it. `delete` gives
    /// the secret up.
    UnknownVersion,
    /// An earlier call still runs, one that ran out of time or was cancelled for example; or a
    /// queue on the way was full. The app tries again later. A store that hangs answers this until
    /// the app is started again, to `delete` and `clear` too, so a sign-out tries again.
    Busy,
    /// The answer did not come within [`CALL_DEADLINE_MS`](crate::CALL_DEADLINE_MS). The call may
    /// still have done its work: a put may have stored. The app tries again later.
    TimedOut,
    /// The caller's token was cancelled. The call may still have done its work.
    Cancelled,
    /// The host went away: the app is closing.
    Closed,
}

impl SecureStoreError {
    /// What the channel answered in place of a reply. Of a platform half's answer the code alone is
    /// read, never its message.
    ///
    /// The channel's own `TooLarge` is about a message. Only a put's holds something of the app's.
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
            // No half, one that does not know the method or the message, and an error that a later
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
