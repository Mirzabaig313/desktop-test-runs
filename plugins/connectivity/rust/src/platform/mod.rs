//! What a platform half written in Rust needs to serve the channel: the method and event numbers
//! ([`STATE`], [`CHANGED`]), the request reader ([`read_state_request`]), the writer of the reply
//! and the event ([`write_state`]), and the half's decisions, [`ConnectivityEngine`], over the
//! platform's network as a [`NetworkSource`]. An app does not call these: it asks with
//! [`connectivity`](crate::connectivity) and [`watch`](crate::watch), and these are for the half
//! on the other side of [`CHANNEL`](crate::CHANNEL).
//!
//! A half implements [`NetworkSource`] over its platform's calls and hands every method of
//! `PlatformHalf` on to the engine, which implements that trait itself. The engine starts no
//! thread. While the platform does not know the network's state, a source reports `None`: a
//! `state` call then answers `PluginError::Missing` and no event goes out, so the signal of an
//! app's [`watch`](crate::watch) keeps its last value. Its Kotlin twin is the Android half, `ConnectivityPlugin` over its own
//! `NetworkSource`, which implements the same contract on its own;
//! `plugins/connectivity/wire-vectors.txt` holds both to one wire.

use framebind_core::plugin::{PluginError, Writer};

use crate::{Connectivity, NetworkKind};

mod engine;

pub use crate::wire::{CHANGED, STATE};
pub use engine::{ConnectivityEngine, NetworkSource, OnChange};

/// Reads the request of [`STATE`], which has no payload. Kotlin twin
/// `ConnectivityModel.readStateRequest`.
///
/// # Errors
///
/// [`PluginError::BadMessage`] for a request that holds any byte.
pub fn read_state_request(payload: &[u8]) -> Result<(), PluginError> {
    if payload.is_empty() {
        Ok(())
    } else {
        Err(PluginError::BadMessage)
    }
}

/// Writes the reply of [`STATE`] and the payload of [`CHANGED`]: `bool online`, `bool metered`,
/// `u8 kind`. Kotlin twin `ConnectivityModel.write`.
pub fn write_state(state: Connectivity) -> Vec<u8> {
    let kind = match state.kind {
        NetworkKind::None => 0,
        NetworkKind::Wifi => 1,
        NetworkKind::Cellular => 2,
        NetworkKind::Wired => 3,
        NetworkKind::Other => 4,
    };
    let mut w = Writer::new();
    w.bool(state.online).bool(state.metered).u8(kind);
    w.finish()
}

#[cfg(test)]
mod tests;
