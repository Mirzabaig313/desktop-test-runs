//! What a platform half written in Rust needs to serve the channel: the method and event numbers,
//! the reader of each request and the writer of each reply, and the half's decisions,
//! [`DemoEngine`], over the platform's values as a [`DemoSource`]. An app does not call these.
//!
//! A half implements [`DemoSource`] over its platform's calls and hands every method of
//! `PlatformHalf` on to the engine, which implements that trait itself. Its Kotlin twin is the
//! Android half, `DemoPlugin`, which implements the same contract on its own.

use framebind_core::plugin::{DecodeError, PermissionState, PluginError, Reader, Writer};

use crate::{DeviceInfo, MAX_INFO_LEN, MAX_SLOW_MILLIS};

mod engine;
#[cfg(test)]
mod fake_clock;
mod shared;
mod ticks;

pub use engine::{DemoEngine, DemoSource};

/// The method of [`device_info`](crate::device_info); no payload.
pub const DEVICE_INFO: u32 = 1;
/// The method of [`fail`](crate::fail); no payload.
pub const FAIL: u32 = 2;
/// The method of [`slow`](crate::slow); its request is [`read_slow_request`]'s, its reply empty.
pub const SLOW: u32 = 3;
/// The method of [`access`](crate::access) and [`request_access`](crate::request_access); its
/// request is [`read_access_request`]'s.
pub const NOTIFICATIONS_ACCESS: u32 = 4;

/// The event of [`on_tick`](crate::on_tick); its payload is [`write_tick`]'s.
pub const TICK: u32 = 1;

/// The time between two ticks, and before the first one, in ms.
pub const TICK_INTERVAL_MS: u32 = 1_000;

/// Reads the request of [`SLOW`]: `u32 millis`, nothing after. More than
/// [`MAX_SLOW_MILLIS`], or a payload that does not decode, is [`PluginError::BadMessage`].
pub fn read_slow_request(payload: &[u8]) -> Result<u32, PluginError> {
    let mut r = Reader::new(payload);
    let millis = r.u32().map_err(bad)?;
    r.finish().map_err(bad)?;
    if millis > MAX_SLOW_MILLIS {
        return Err(PluginError::BadMessage);
    }
    Ok(millis)
}

/// Reads the request of [`NOTIFICATIONS_ACCESS`]: `bool ask`, nothing after. Any other payload is
/// [`PluginError::BadMessage`].
pub fn read_access_request(payload: &[u8]) -> Result<bool, PluginError> {
    let mut r = Reader::new(payload);
    let ask = r.bool().map_err(bad)?;
    r.finish().map_err(bad)?;
    Ok(ask)
}

/// Writes the reply of [`DEVICE_INFO`]: `str model`, `str os_version`, `str app_version`, each cut
/// to 256 bytes at a character boundary, since the Rust half refuses a longer one.
pub fn write_device_info(info: &DeviceInfo) -> Vec<u8> {
    let mut w = Writer::new();
    for text in [&info.model, &info.os_version, &info.app_version] {
        w.str(&text[..text.floor_char_boundary(MAX_INFO_LEN)]);
    }
    w.finish()
}

/// Writes the reply of [`NOTIFICATIONS_ACCESS`]: `u8 state`, the state's
/// [`PermissionState::to_wire`] code.
pub fn write_access(state: PermissionState) -> Vec<u8> {
    vec![state.to_wire()]
}

/// Writes the payload of [`TICK`]: `u64` seconds since listening began.
pub fn write_tick(seconds: u64) -> Vec<u8> {
    let mut w = Writer::new();
    w.u64(seconds);
    w.finish()
}

/// Any failure of the codec refuses the whole request.
fn bad(_: DecodeError) -> PluginError {
    PluginError::BadMessage
}

#[cfg(test)]
mod tests;
