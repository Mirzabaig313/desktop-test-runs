#![forbid(unsafe_code)]
//! An example of a Framebind plugin, on the channel `framebind.demo`. This crate is the Rust half,
//! a typed API over the channel. The platform half is the Kotlin class
//! `dev.framebind.plugin.demo.DemoPlugin` on Android. Elsewhere it is a half written in Rust over
//! [`platform`], which the app registers with `AppConfig::platform_half`.
//!
//! Methods, with replies in the plugin codec (`framebind_core::plugin::codec`):
//! 1. [`device_info`]: no payload. Replies `str model, str os_version, str app_version`.
//! 2. [`fail`]: no payload. Always fails with `Plugin { code: 7, message: "demo failure" }`.
//! 3. [`slow`]: `u32 millis`. Replies with nothing after that long, unless cancelled.
//! 4. [`access`] and [`request_access`]: `bool ask`. Reply with `u8 state`, the [`PermissionState`]
//!    of the permission to post notifications.
//!
//! Event 1 ([`on_tick`]): `u64` seconds since listening began, once a second.

pub mod platform;

use framebind_core::plugin::{
    CallHandle, Channel, Payload, PermissionState, PluginError, Reader, Writer,
};

use platform::{DEVICE_INFO, FAIL, NOTIFICATIONS_ACCESS, SLOW, TICK, bad};

/// The demo plugin's channel.
pub const CHANNEL: Channel = Channel::plain("framebind.demo");

/// In bytes, for each string of a [`device_info`] reply.
const MAX_INFO_LEN: usize = 256;

/// The longest wait [`slow`] may ask for, in ms. A longer one is answered with
/// [`PluginError::BadMessage`].
pub const MAX_SLOW_MILLIS: u32 = 10_000;

/// What [`device_info`] tells about the device. A string is empty when the platform does not give
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// The device's model name (Android's `Build.MODEL`).
    pub model: String,
    /// The OS version (Android's `Build.VERSION.RELEASE`).
    pub os_version: String,
    /// The app's version name.
    pub app_version: String,
}

/// Reads the device's model, the OS version and the app's version.
///
/// A reply that does not decode, or has a string over 256 bytes, is [`PluginError::BadMessage`].
/// Call it on the UI thread. The call belongs to the calling scope, as [`Channel::call`] says.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::call`] does.
pub fn device_info(on_reply: impl FnOnce(Result<DeviceInfo, PluginError>) + 'static) -> CallHandle {
    CHANNEL.call(DEVICE_INFO, Vec::new(), move |r| {
        on_reply(r.and_then(|p| decode_device_info(&p)));
    })
}

/// Always fails with `Plugin { code: 7, message: "demo failure" }`.
///
/// Call it on the UI thread. The call belongs to the calling scope, as [`Channel::call`] says.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::call`] does.
pub fn fail(on_reply: impl FnOnce(Result<(), PluginError>) + 'static) -> CallHandle {
    CHANNEL.call(FAIL, Vec::new(), move |r| on_reply(r.and_then(empty)))
}

/// Replies after `millis`, at most [`MAX_SLOW_MILLIS`]. [`CallHandle::cancel`] ends the wait.
///
/// Call it on the UI thread. The call belongs to the calling scope, as [`Channel::call`] says.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::call`] does.
pub fn slow(millis: u32, on_reply: impl FnOnce(Result<(), PluginError>) + 'static) -> CallHandle {
    let mut w = Writer::new();
    w.u32(millis);
    CHANNEL.call(SLOW, w.finish(), move |r| on_reply(r.and_then(empty)))
}

/// Reads the state of the permission to post notifications, without asking the user.
///
/// On Android the permission is `POST_NOTIFICATIONS`, which the plugin's manifest declares. A read
/// there never answers [`PermissionState::Blocked`], only [`request_access`] does. Below API 33,
/// where the permission does not exist, both answer [`PermissionState::Granted`].
///
/// Call it on the UI thread. The call belongs to the calling scope, as [`Channel::call`] says.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::call`] does.
pub fn access(on_reply: impl FnOnce(Result<PermissionState, PluginError>) + 'static) -> CallHandle {
    notifications_access(false, on_reply)
}

/// Asks for the permission to post notifications, with the system's dialog when one is needed.
///
/// Answers [`PermissionState::Granted`] at once when the permission is granted, and
/// [`PermissionState::NotDeclared`] without asking when the app's manifest lacks it. Otherwise the
/// dialog decides: `Granted`, `Denied`, or `Blocked` when the system shows no dialog any more. Then
/// only the app's settings page changes it, which [`framebind_core::open_app_settings`] opens.
///
/// Call it on the UI thread. The call belongs to the calling scope, as [`Channel::call`] says.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::call`] does.
pub fn request_access(
    on_reply: impl FnOnce(Result<PermissionState, PluginError>) + 'static,
) -> CallHandle {
    notifications_access(true, on_reply)
}

fn notifications_access(
    ask: bool,
    on_reply: impl FnOnce(Result<PermissionState, PluginError>) + 'static,
) -> CallHandle {
    let mut w = Writer::new();
    w.bool(ask);
    CHANNEL.call(NOTIFICATIONS_ACCESS, w.finish(), move |r| {
        on_reply(r.and_then(|p| decode_state(&p)));
    })
}

/// Calls `on_tick` once a second with the seconds since listening began.
///
/// Listens for as long as the calling scope lives. The count starts when the first listener comes.
/// An event that does not decode is skipped. Call it on the UI thread. A listener made by a handler
/// belongs to the handler's parent scope, as [`Channel::listen`] says.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::listen`] does.
pub fn on_tick(mut on_tick: impl FnMut(u64) + 'static) {
    CHANNEL.listen(move |event, payload| {
        if event != TICK {
            return;
        }
        let mut r = Reader::new(payload);
        if let Ok(seconds) = r.u64()
            && r.finish().is_ok()
        {
            on_tick(seconds);
        }
    });
}

fn decode_device_info(payload: &[u8]) -> Result<DeviceInfo, PluginError> {
    let mut r = Reader::new(payload);
    let mut field = || -> Result<String, PluginError> {
        let s = r.str().map_err(bad)?;
        if s.len() > MAX_INFO_LEN {
            return Err(PluginError::BadMessage);
        }
        Ok(s.to_owned())
    };
    let info = DeviceInfo {
        model: field()?,
        os_version: field()?,
        app_version: field()?,
    };
    r.finish().map_err(bad)?;
    Ok(info)
}

fn decode_state(payload: &[u8]) -> Result<PermissionState, PluginError> {
    let mut r = Reader::new(payload);
    let byte = r.u8().map_err(bad)?;
    r.finish().map_err(bad)?;
    PermissionState::from_wire(byte)
}

fn empty(payload: Payload) -> Result<(), PluginError> {
    if payload.is_empty() {
        Ok(())
    } else {
        Err(PluginError::BadMessage)
    }
}

#[cfg(test)]
mod tests;
