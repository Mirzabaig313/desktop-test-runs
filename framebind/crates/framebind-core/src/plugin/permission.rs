//! The state of a runtime permission, as the platform half of a plugin reports it.
//!
//! Each plugin declares the permission it needs in its own platform manifest, so an app has only
//! the permissions of its plugins. The codes are listed in `plugins/permission-states.txt`, which
//! the Rust and the Kotlin tests read.

use super::bridge::PluginError;

/// The state of a runtime permission, which a plugin's platform half sends as one byte. A platform
/// without runtime permissions answers [`Granted`](PermissionState::Granted).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PermissionState {
    /// The capability may be used.
    Granted,
    /// Not granted. A request may show the system's dialog.
    Denied,
    /// Refused for good. Only the app's settings page can change it, which
    /// [`open_app_settings`](crate::open_app_settings) opens.
    ///
    /// Android does not tell a permission that was never asked for from one that is blocked. A
    /// check alone therefore gives [`Denied`](PermissionState::Denied), and only a request can give
    /// `Blocked`. A permission that the user blocked in the settings, without ever refusing it in
    /// the app, gives `Denied` even on the first request.
    Blocked,
    /// The app does not declare the permission, for example in its Android manifest. A mistake in
    /// the build.
    NotDeclared,
}

impl PermissionState {
    /// The state's code in a message. No state has the code 0.
    #[must_use]
    pub const fn to_wire(self) -> u8 {
        match self {
            PermissionState::Granted => 1,
            PermissionState::Denied => 2,
            PermissionState::Blocked => 3,
            PermissionState::NotDeclared => 4,
        }
    }

    /// The state for a code.
    ///
    /// # Errors
    ///
    /// [`PluginError::BadMessage`] for an unknown code. 0 is one, so a reply left zero-filled never
    /// reads as a grant.
    pub fn from_wire(byte: u8) -> Result<PermissionState, PluginError> {
        match byte {
            1 => Ok(PermissionState::Granted),
            2 => Ok(PermissionState::Denied),
            3 => Ok(PermissionState::Blocked),
            4 => Ok(PermissionState::NotDeclared),
            _ => Err(PluginError::BadMessage),
        }
    }
}
