//! What a platform half written in Rust needs to serve the channel: the method and event numbers,
//! the reader of each request, the writer of each reply, and [`DemoEngine`]. An app does not call
//! these.
//!
//! A half implements [`DemoSource`] over its platform's calls and forwards every method of
//! `PlatformHalf` to the engine. The Kotlin half implements the same contract on its own.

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
/// The method of [`slow`](crate::slow). [`read_slow_request`] reads its request, and its reply is
/// empty.
pub const SLOW: u32 = 3;
/// The method of [`access`](crate::access) and [`request_access`](crate::request_access).
/// [`read_access_request`] reads its request.
pub const NOTIFICATIONS_ACCESS: u32 = 4;

/// The event of [`on_tick`](crate::on_tick). [`write_tick`] writes its payload.
pub const TICK: u32 = 1;

/// The time between two ticks, and before the first one, in ms.
pub const TICK_INTERVAL_MS: u32 = 1_000;

/// Reads the request of [`SLOW`]: `u32 millis`, at most [`MAX_SLOW_MILLIS`].
///
/// # Errors
///
/// [`PluginError::BadMessage`] for any other payload.
pub fn read_slow_request(payload: &[u8]) -> Result<u32, PluginError> {
    let mut r = Reader::new(payload);
    let millis = r.u32().map_err(bad)?;
    r.finish().map_err(bad)?;
    if millis > MAX_SLOW_MILLIS {
        return Err(PluginError::BadMessage);
    }
    Ok(millis)
}

/// Reads the request of [`NOTIFICATIONS_ACCESS`]: `bool ask`.
///
/// # Errors
///
/// [`PluginError::BadMessage`] for any other payload.
pub fn read_access_request(payload: &[u8]) -> Result<bool, PluginError> {
    let mut r = Reader::new(payload);
    let ask = r.bool().map_err(bad)?;
    r.finish().map_err(bad)?;
    Ok(ask)
}

/// Writes the reply of [`DEVICE_INFO`]. Each string is cut to 256 bytes at a character boundary, as
/// the Rust half refuses a longer one.
pub fn write_device_info(info: &DeviceInfo) -> Vec<u8> {
    let mut w = Writer::new();
    for text in [&info.model, &info.os_version, &info.app_version] {
        w.str(&text[..text.floor_char_boundary(MAX_INFO_LEN)]);
    }
    w.finish()
}

/// Writes the reply of [`NOTIFICATIONS_ACCESS`]: the state's [`PermissionState::to_wire`] code.
pub fn write_access(state: PermissionState) -> Vec<u8> {
    vec![state.to_wire()]
}

/// Writes the payload of [`TICK`]: `u64` seconds since listening began.
pub fn write_tick(seconds: u64) -> Vec<u8> {
    let mut w = Writer::new();
    w.u64(seconds);
    w.finish()
}

pub(crate) fn bad(_: DecodeError) -> PluginError {
    PluginError::BadMessage
}

#[cfg(test)]
mod tests;
