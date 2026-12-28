//! What a platform half written in Rust needs to serve [`CHANNEL`](crate::CHANNEL): the method and
//! event numbers, the request reader, the writer of the reply and the event, and
//! [`ConnectivityEngine`]. An app does not call these.
//!
//! A half implements [`NetworkSource`] over its platform's calls and forwards every method of
//! `PlatformHalf` to the engine, which starts no thread. While the platform does not know the
//! network's state, a source reports `None`. The Kotlin half implements the same contract on its
//! own.

use framebind_core::plugin::{PluginError, Writer};

use crate::{Connectivity, NetworkKind};

mod engine;

pub use crate::wire::{CHANGED, STATE};
pub use engine::{ConnectivityEngine, NetworkSource, OnChange};

/// Reads the request of [`STATE`], which has no payload.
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

/// Writes the reply of [`STATE`] and the payload of [`CHANGED`]: `bool online`, `bool metered`, `u8
/// kind`.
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
