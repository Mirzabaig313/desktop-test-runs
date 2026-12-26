//! The state of a runtime permission, which every capability plugin that needs one answers.
//!
//! One permission belongs to the one plugin that needs it: the plugin declares it in its own
//! platform manifest, so an app carries only the permissions of the plugins it adds. The plugin's
//! Rust half asks its platform half for the state and reads the one-byte reply with
//! [`PermissionState::from_wire`]; the platform half writes it with the twin of
//! [`PermissionState::to_wire`]. The codes are listed once, in `plugins/permission-states.txt`,
//! which the Rust and Kotlin tests both read.

use super::bridge::PluginError;

/// The state of one runtime permission, as a capability plugin's platform half reports it.
///
/// Its Kotlin twin is `dev.framebind.host.plugin.PermissionState`, whose constants carry the same
/// codes (`GRANTED`, `DENIED`, `BLOCKED`, `NOT_DECLARED`). A platform half that guards its
/// capability with an authorization of its own, with no permission names, maps that
/// authorization's status to these four; a platform with no runtime permissions answers
/// [`Granted`](PermissionState::Granted).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PermissionState {
    /// Granted: the capability may be used.
    Granted,
    /// Not granted, and a request may show the system's dialog.
    Denied,
    /// Refused, and the system shows no dialog any more: only the app's settings page changes
    /// it, which [`open_app_settings`](crate::open_app_settings) opens.
    ///
    /// On a platform that cannot tell a permission never asked for from one refused for good
    /// without a request (Android), a check of the permission alone reads
    /// [`Denied`](PermissionState::Denied), and only a request reads `Blocked`. The limit there:
    /// a permission the user blocked in the system settings, and never refused in this app,
    /// reads `Denied` until a request answers it, and that request, which shows no dialog, reads
    /// `Denied` too. A grant seen only through a check leaves an earlier refusal in the host's
    /// record, so after a later revoke in the system settings a dismissed dialog reads
    /// `Blocked`.
    Blocked,
    /// The app does not declare the permission (on Android, its merged manifest lacks it): a
    /// build mistake, answered without asking.
    NotDeclared,
}

impl PermissionState {
    /// The state's one-byte code on the wire, as `plugins/permission-states.txt` lists it. No
    /// state has the code 0.
    #[must_use]
    pub const fn to_wire(self) -> u8 {
        match self {
            PermissionState::Granted => 1,
            PermissionState::Denied => 2,
            PermissionState::Blocked => 3,
            PermissionState::NotDeclared => 4,
        }
    }

    /// The state a reply's byte names.
    ///
    /// # Errors
    ///
    /// [`PluginError::BadMessage`] for a byte that names no state, 0 among them, so a reply
    /// left zero-filled is refused and never reads as a grant.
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
