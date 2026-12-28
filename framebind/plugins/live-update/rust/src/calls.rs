//! What the system allows, the permission, the settings page and the channel's name.

use framebind_core::plugin::{CallHandle, PluginError};

use crate::registry::registry;
use crate::validate::validate_channel_name;
use crate::wire;
use crate::{Access, CHANNEL, ContentError};

/// What the phone allows: notifications, the promotion of a live update, and the API level.
///
/// The callback runs once, on the UI thread. The call belongs to the current scope and is cancelled
/// when that ends.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
pub fn access(on_reply: impl FnOnce(Result<Access, PluginError>) + 'static) -> CallHandle {
    CHANNEL.call(wire::ACCESS, Vec::new(), move |reply| {
        on_reply(reply.and_then(|payload| wire::access_reply(&payload)));
    })
}

/// Asks the user for the permission to post notifications (Android 13 and later; below it the reply
/// is the current state). A refusal is `Access { notifications: false, .. }`, never an error. After
/// a second refusal Android shows no dialog and answers "not granted". The call belongs to the
/// current scope, as for [`access`].
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
pub fn request_notifications(
    on_reply: impl FnOnce(Result<Access, PluginError>) + 'static,
) -> CallHandle {
    CHANNEL.call(wire::REQUEST_NOTIFICATIONS, Vec::new(), move |reply| {
        on_reply(reply.and_then(|payload| wire::access_reply(&payload)));
    })
}

/// Opens the system page where the user allows Live Updates for the app. The reply is `false` when
/// the system has no such page. Call it only from a user's tap. The call belongs to the current
/// scope, as for [`access`].
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
pub fn open_promotion_settings(
    on_reply: impl FnOnce(Result<bool, PluginError>) + 'static,
) -> CallHandle {
    CHANNEL.call(wire::OPEN_PROMOTION_SETTINGS, Vec::new(), move |reply| {
        on_reply(reply.and_then(|payload| wire::opened_reply(&payload)));
    })
}

/// Sets the name of the notification channel, which the user sees in the app's notification
/// settings. Write it in the app's language. Without it Android shows the app's label.
///
/// The end of the screen that made the call does not cancel it. Its reply is not read: a name that
/// does not arrive leaves the label in place.
///
/// # Errors
///
/// [`ContentError::OutOfRange`], [`ContentError::TooLong`] or [`ContentError::BadCharacter`], each
/// naming `Field::ChannelName`, for an empty name, a name over `MAX_TITLE_BYTES`, or a name with a
/// character no text may hold.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
pub fn set_channel_name(name: &str) -> Result<(), ContentError> {
    validate_channel_name(name)?;
    registry().send_channel_name(wire::channel_name(name).finish());
    Ok(())
}
