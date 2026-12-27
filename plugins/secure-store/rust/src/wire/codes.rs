//! The error codes of a platform half.

use framebind_core::plugin::PluginError;

use crate::error::SecureStoreError;

/// What a platform half answers a call with in place of a reply. The numbers are listed in
/// `plugins/secure-store/wire-vectors.txt` and are the same for every half.
/// [`SecureStoreError`] has a variant of the same name for each, whose doc says what it means to an
/// app. An app reads any other number as [`SecureStoreError::Unavailable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorCode {
    /// Code 1: the name breaks the rule for names.
    BadName,
    /// Code 2: the secret has no bytes.
    Empty,
    /// Code 3: the secret is over [`MAX_SECRET_BYTES`](crate::MAX_SECRET_BYTES).
    TooLarge,
    /// Code 4: a new name, and [`MAX_SECRETS`](crate::MAX_SECRETS) are kept.
    Full,
    /// Code 5: the secret is there and its key is gone, for certain.
    KeyLost,
    /// Code 6: the secret is there and damaged.
    Corrupt,
    /// Code 7: no store, or not now, and every failure that no other code names.
    Unavailable,
    /// Code 8: the store's files could not be read or written.
    Io,
    /// Code 9: the app's signature gives it no keychain.
    NotSigned,
    /// Code 10: the protection is below what the store asks for.
    TooWeak,
    /// Code 11: hardware is asked for, and for certain none here can hold the key.
    NoHardware,
    /// Code 12: the store is locked now.
    Locked,
    /// Code 13: the user said no.
    Refused,
    /// Code 14: a newer version of the app stored the secret. Never said of a message.
    UnknownVersion,
    /// Code 15: an earlier call still runs.
    Busy,
    /// Code 16: the system took too long; it may have done the work.
    TimedOut,
    /// Code 17: the call was cancelled.
    Cancelled,
}

impl ErrorCode {
    const ALL: [ErrorCode; 17] = [
        ErrorCode::BadName,
        ErrorCode::Empty,
        ErrorCode::TooLarge,
        ErrorCode::Full,
        ErrorCode::KeyLost,
        ErrorCode::Corrupt,
        ErrorCode::Unavailable,
        ErrorCode::Io,
        ErrorCode::NotSigned,
        ErrorCode::TooWeak,
        ErrorCode::NoHardware,
        ErrorCode::Locked,
        ErrorCode::Refused,
        ErrorCode::UnknownVersion,
        ErrorCode::Busy,
        ErrorCode::TimedOut,
        ErrorCode::Cancelled,
    ];

    /// The number on the wire, 1 to 17.
    pub const fn code(self) -> i32 {
        match self {
            ErrorCode::BadName => 1,
            ErrorCode::Empty => 2,
            ErrorCode::TooLarge => 3,
            ErrorCode::Full => 4,
            ErrorCode::KeyLost => 5,
            ErrorCode::Corrupt => 6,
            ErrorCode::Unavailable => 7,
            ErrorCode::Io => 8,
            ErrorCode::NotSigned => 9,
            ErrorCode::TooWeak => 10,
            ErrorCode::NoHardware => 11,
            ErrorCode::Locked => 12,
            ErrorCode::Refused => 13,
            ErrorCode::UnknownVersion => 14,
            ErrorCode::Busy => 15,
            ErrorCode::TimedOut => 16,
            ErrorCode::Cancelled => 17,
        }
    }

    /// The fixed sentence that goes with the code: the `Display` of the [`SecureStoreError`] of the
    /// same name. The app's side does not read it.
    pub fn message(self) -> &'static str {
        SecureStoreError::from(self).sentence()
    }

    /// `None` for a number that is no code.
    pub(crate) fn from_number(number: i32) -> Option<ErrorCode> {
        ErrorCode::ALL
            .into_iter()
            .find(|known| known.code() == number)
    }
}

/// What a platform half answers a call with: the code and its sentence.
impl From<ErrorCode> for PluginError {
    fn from(code: ErrorCode) -> PluginError {
        PluginError::Plugin {
            code: code.code(),
            message: code.message().to_owned(),
        }
    }
}
