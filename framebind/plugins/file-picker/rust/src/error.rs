use std::fmt;

use framebind_core::plugin::PluginError;

use crate::wire::ErrorCode;

/// Why a pick gave no file. Its `Display` never holds a name, a type or a byte of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PickError {
    /// The file is over [`MAX_PICKED_FILE_BYTES`](crate::MAX_PICKED_FILE_BYTES). Nothing of it
    /// reaches the app.
    TooLarge,
    /// The file could not be opened or read, the picker could not be shown, or the platform half's
    /// reply was refused. Nothing of the file reaches the app.
    Unreadable,
    /// A type of [`PickOptions::with_types`](crate::PickOptions::with_types) is outside its grammar
    /// or limits, or there are more than [`MAX_TYPES`](crate::MAX_TYPES).
    BadType,
    /// Another pick is still running, or a queue on the way to the plugin was full. Nothing was
    /// shown.
    Busy,
    /// The caller's token was cancelled. A picker already on screen stays there until the user
    /// leaves it, unless the platform half can close it.
    Cancelled,
    /// No platform half is registered, or the registered one found no picker on its platform.
    Unavailable,
    /// The host went away before the pick was sent or answered.
    Closed,
}

impl PickError {
    /// The message of a platform half's error is never read. Only its code decides.
    pub(crate) fn from_plugin(error: PluginError) -> PickError {
        match error {
            PluginError::Plugin { code, .. } => PickError::from_code(code),
            PluginError::TooLarge => PickError::TooLarge,
            PluginError::Busy => PickError::Busy,
            PluginError::Cancelled => PickError::Cancelled,
            PluginError::Missing => PickError::Unavailable,
            PluginError::HostGone => PickError::Closed,
            // `UnknownMethod` and `BadMessage` mean that the halves disagree. `TimedOut` does not
            // occur, as a pick has no deadline.
            _ => PickError::Unreadable,
        }
    }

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
