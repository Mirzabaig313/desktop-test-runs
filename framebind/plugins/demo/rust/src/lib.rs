#![forbid(unsafe_code)]
//! The demo plugin: a small example of a plugin on the `framebind.demo` channel, written as an outside
//! author would write one. This crate is its Rust half, a typed API over the channel. On Android
//! its platform half is the Kotlin class `dev.framebind.plugin.demo.DemoPlugin` in
//! `plugins/demo/android`; on any other platform it is a half written in Rust over [`platform`],
//! which the app registers with `AppConfig::platform_half`.
//!
//! Methods (each reply is one message of the plugin codec, `framebind_core::plugin::codec`):
//! 1. [`device_info`]: no payload; replies `str model, str os_version, str app_version`.
//! 2. [`fail`]: no payload; always fails with `Plugin { code: 7, message: "demo failure" }`.
//! 3. [`slow`]: `u32 millis`; replies (empty) after that long, unless cancelled.
//! 4. [`access`] and [`request_access`]: `bool ask`; replies `u8 state`, the
//!    [`PermissionState`] of the permission to post notifications. The worked example of a
//!    plugin that needs a permission.
//!
//! Event 1 ([`on_tick`]): `u64` seconds since listening began, once a second while listened to.

pub mod platform;

use framebind_core::plugin::{
    CallHandle, Channel, Payload, PermissionState, PluginError, Reader, Writer,
};

use platform::{DEVICE_INFO, FAIL, NOTIFICATIONS_ACCESS, SLOW, TICK};

/// The demo plugin's channel.
pub const CHANNEL: Channel = Channel::plain("framebind.demo");

/// The longest string [`device_info`] accepts in its reply, in bytes.
const MAX_INFO_LEN: usize = 256;

/// The longest wait [`slow`] may ask for, in ms. The plugin answers a longer one with a bad
/// message.
pub const MAX_SLOW_MILLIS: u32 = 10_000;

/// What [`device_info`] tells about the device; each is empty when the platform does not give it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// The device's model name (Android's `Build.MODEL`).
    pub model: String,
    /// The OS version (Android's `Build.VERSION.RELEASE`).
    pub os_version: String,
    /// The app's version name.
    pub app_version: String,
}

/// Method 1. Reply: str model, str os_version, str app_version.
///
/// A reply that does not decode, or has a string over 256 bytes, is
/// [`PluginError::BadMessage`]. UI thread, inside the runtime; the call belongs to the calling
/// scope as [`Channel::call`] says.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::call`] does.
pub fn device_info(on_reply: impl FnOnce(Result<DeviceInfo, PluginError>) + 'static) -> CallHandle {
    CHANNEL.call(DEVICE_INFO, Vec::new(), move |r| {
        on_reply(r.and_then(|p| decode_device_info(&p)));
    })
}

/// Method 2. Always fails with `Plugin { code: 7, message: "demo failure" }`.
///
/// A reply that carries a payload is [`PluginError::BadMessage`]. UI thread, inside the
/// runtime; the call belongs to the calling scope as [`Channel::call`] says.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::call`] does.
pub fn fail(on_reply: impl FnOnce(Result<(), PluginError>) + 'static) -> CallHandle {
    CHANNEL.call(FAIL, Vec::new(), move |r| on_reply(r.and_then(empty)))
}

/// Method 3. Replies after `millis` (0..=10_000; outside → the plugin answers bad message). For
/// showing cancel: [`CallHandle::cancel`] reaches the native side, which drops the reply.
///
/// A reply that carries a payload is [`PluginError::BadMessage`]. UI thread, inside the
/// runtime; the call belongs to the calling scope as [`Channel::call`] says.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::call`] does.
pub fn slow(millis: u32, on_reply: impl FnOnce(Result<(), PluginError>) + 'static) -> CallHandle {
    let mut w = Writer::new();
    w.u32(millis);
    CHANNEL.call(SLOW, w.finish(), move |r| on_reply(r.and_then(empty)))
}

/// Method 4, asked to read: the state of the permission to post notifications, without asking
/// the user. Sends `bool ask` `false`; the reply is one byte, the state's
/// [`PermissionState::to_wire`] code, read with [`PermissionState::from_wire`].
///
/// On Android the permission is `POST_NOTIFICATIONS`, which the plugin's manifest declares, and
/// a read never answers [`PermissionState::Blocked`] (see its doc): only [`request_access`]
/// does. Below API 33, where the permission does not exist, both answer
/// [`PermissionState::Granted`] without asking. A reply that is not one byte naming a state is
/// [`PluginError::BadMessage`]. UI thread,
/// inside the runtime; the call belongs to the calling scope as [`Channel::call`] says.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::call`] does.
pub fn access(on_reply: impl FnOnce(Result<PermissionState, PluginError>) + 'static) -> CallHandle {
    notifications_access(false, on_reply)
}

/// Method 4, asked to request: the state of the permission to post notifications, after the
/// system's dialog when one is needed. Sends `bool ask` `true`; the reply is as [`access`]'s.
///
/// Answers [`PermissionState::Granted`] at once when the permission is granted,
/// [`PermissionState::NotDeclared`] without asking when the app's manifest lacks it, and
/// otherwise what the dialog gives: `Granted`, `Denied`, or `Blocked` when the system shows no
/// dialog any more. On `Blocked` only the app's settings page changes it:
/// [`framebind_core::open_app_settings`] opens it. A reply that is not one byte naming a state
/// is [`PluginError::BadMessage`]. UI thread, inside the runtime; the call belongs to the
/// calling scope as [`Channel::call`] says.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::call`] does.
pub fn request_access(
    on_reply: impl FnOnce(Result<PermissionState, PluginError>) + 'static,
) -> CallHandle {
    notifications_access(true, on_reply)
}

/// Method 4 with `ask`: read only (`false`) or request (`true`).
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

/// Event 1, u64 seconds since listening began, once a second while listened to.
///
/// Listens for as long as the calling scope lives (see [`Channel::listen`]); the native side
/// starts counting from 0 when the first listener comes. An event that does not decode is
/// skipped. UI thread, inside the runtime; made by a handler, the listener belongs to the
/// handler's parent scope, as [`Channel::listen`] says.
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
        let s = r.str().map_err(|_| PluginError::BadMessage)?;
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
    r.finish().map_err(|_| PluginError::BadMessage)?;
    Ok(info)
}

/// A reply of one byte that names a [`PermissionState`].
fn decode_state(payload: &[u8]) -> Result<PermissionState, PluginError> {
    let mut r = Reader::new(payload);
    let byte = r.u8().map_err(|_| PluginError::BadMessage)?;
    r.finish().map_err(|_| PluginError::BadMessage)?;
    PermissionState::from_wire(byte)
}

/// A reply that carries nothing.
fn empty(payload: Payload) -> Result<(), PluginError> {
    if payload.is_empty() {
        Ok(())
    } else {
        Err(PluginError::BadMessage)
    }
}

#[cfg(test)]
mod tests;
