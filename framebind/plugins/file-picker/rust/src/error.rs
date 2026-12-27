//! Why a pick gave no file. Each `Display` is a fixed sentence that never holds a name, a type
//! or a byte of the file (guideline 43, rule 7).

use std::fmt;

use framebind_core::plugin::PluginError;

use crate::wire::ErrorCode;

/// Why a pick gave no file; its variants below.
///
/// What the channel or the platform half answers maps to one variant each, as the variants'
/// docs say; any other answer is `Unreadable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PickError {
    /// The file is over `MAX_PICKED_FILE_BYTES`; nothing of it reaches the app.
    ///
    /// The platform half's code 1, the channel's `PluginError::TooLarge`, or a reply whose file
    /// is over the cap.
    TooLarge,
    /// The file could not be opened or read, or the platform half's reply was refused; nothing
    /// of it reaches the app.
    ///
    /// The platform half's code 2 and any code outside 1 to 5 (the bridge's -1 included); a
    /// reply that does not decode, whose name is over `MAX_FILE_NAME_BYTES`, whose type is over
    /// `MAX_TYPE_BYTES` or outside the grammar `PickOptions::with_types` describes (with no
    /// `*`), or whose size field differs from its byte count; and the channel's
    /// `PluginError::UnknownMethod`, `PluginError::BadMessage` and any `PluginError` the other
    /// variants do not name.
    Unreadable,
    /// A type of `PickOptions::with_types` is outside its grammar or limits, or the list is
    /// over `MAX_TYPES`; or the platform half refused the request's types (code 3).
    BadType,
    /// A pick of the platform half is already running (code 4), or a queue on the way to the
    /// plugin was full (`PluginError::Busy`); nothing was shown.
    Busy,
    /// The caller's token was cancelled (`PluginError::Cancelled`), or the platform half
    /// answered code 5. A picker already on screen stays there until the user leaves it, unless
    /// the platform half can close it.
    Cancelled,
    /// No platform half answers: the app registered none, or the registered one found no picker
    /// on its platform (`PluginError::Missing`, which the Android host answers at once for a
    /// channel with no half).
    ///
    /// The Apple, Windows and Linux hosts queue a call on a channel with no half, and nothing
    /// answers it: there a pick waits until its token is cancelled, so an app gives the pick a
    /// token it cancels, for example on sign-out or when the app goes to the background.
    Unavailable,
    /// The host went away with the pick pending or before it was sent (`PluginError::HostGone`).
    Closed,
}

impl PickError {
    /// What the channel answered in place of a reply, as a `PickError`. A platform half's
    /// message is never read: it is the half's, and only the code decides.
    pub(crate) fn from_plugin(error: PluginError) -> PickError {
        match error {
            PluginError::Plugin { code, .. } => PickError::from_code(code),
            PluginError::TooLarge => PickError::TooLarge,
            PluginError::Busy => PickError::Busy,
            PluginError::Cancelled => PickError::Cancelled,
            PluginError::Missing => PickError::Unavailable,
            PluginError::HostGone => PickError::Closed,
            // `UnknownMethod` and `BadMessage` say the halves disagree; `TimedOut` is not
            // reached, since a pick has no deadline; `PluginError` is `#[non_exhaustive]`, and an
            // error added to it later is a failure this crate does not know.
            _ => PickError::Unreadable,
        }
    }

    /// A platform half's error code, read as its `ErrorCode`; any code outside 1 to 5 is
    /// `Unreadable`.
    fn from_code(code: i32) -> PickError {
        match ErrorCode::from_code(code) {
            Some(ErrorCode::TooLarge) => PickError::TooLarge,
            Some(ErrorCode::BadType) => PickError::BadType,
            Some(ErrorCode::Busy) => PickError::Busy,
            Some(ErrorCode::Cancelled) => PickError::Cancelled,
            Some(ErrorCode::Unreadable) | None => PickError::Unreadable,
        }
    }
}

impl fmt::Display for PickError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PickError::TooLarge => "the file is over its cap",
            PickError::Unreadable => "the file could not be read",
            PickError::BadType => "a file type is refused",
            PickError::Busy => "a pick is already running",
            PickError::Cancelled => "the pick was cancelled",
            PickError::Unavailable => "no platform half is registered for the plugin",
            PickError::Closed => "the plugin host went away",
        })
    }
}

impl std::error::Error for PickError {}
