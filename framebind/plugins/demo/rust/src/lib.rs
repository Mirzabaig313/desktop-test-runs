#![forbid(unsafe_code)]
//! The demo plugin: a small example of a plugin on the `framebind.demo` channel, written as an outside
//! author would write one. This crate is its Rust half, a typed API over the channel; its
//! native half is the Kotlin class `dev.framebind.plugin.demo.DemoPlugin` in `plugins/demo/android`.
//!
//! Methods (each reply is one message of the plugin codec, `framebind_core::plugin::codec`):
//! 1. [`device_info`]: no payload; replies `str model, str os_version, str app_version`.
//! 2. [`fail`]: no payload; always fails with `Plugin { code: 7, message: "demo failure" }`.
//! 3. [`slow`]: `u32 millis`; replies (empty) after that long, unless cancelled.
//!
//! Event 1 ([`on_tick`]): `u64` seconds since listening began, once a second while listened to.

use framebind_core::plugin::{CallHandle, Channel, Payload, PluginError, Reader, Writer};

/// The demo plugin's channel.
pub const CHANNEL: Channel = Channel::new("framebind.demo");

const DEVICE_INFO: u32 = 1;
const FAIL: u32 = 2;
const SLOW: u32 = 3;

const TICK: u32 = 1;

/// The longest string [`device_info`] accepts in its reply, in bytes.
const MAX_INFO_LEN: usize = 256;

/// The longest wait [`slow`] may ask for, in ms. The plugin answers a longer one with a bad
/// message.
pub const MAX_SLOW_MILLIS: u32 = 10_000;

/// What [`device_info`] tells about the device.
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

fn decode_device_info(payload: &Payload) -> Result<DeviceInfo, PluginError> {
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
