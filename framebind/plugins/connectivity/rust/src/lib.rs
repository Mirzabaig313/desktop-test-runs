//! The connectivity plugin for Framebind apps: whether the device is online, whether the network is
//! metered, and its kind. This crate is the Rust half. A platform half answers on the same channel.
//!
//! ```no_run
//! use framebind_plugin_connectivity::{NetworkKind, watch};
//!
//! // In a view's build, once: the signal and its listener live as long as the view's scope.
//! // A text bound to the returned closure follows the network.
//! fn network_note() -> impl Fn() -> &'static str {
//!     let state = watch();
//!     move || match state.get() {
//!         Some(now) if !now.online => "Offline",
//!         Some(now) if now.kind == NetworkKind::Cellular && now.metered => "On mobile data",
//!         _ => "",
//!     }
//! }
//! ```
//!
//! [`connectivity`] asks once and answers through a callback. [`watch`] returns a signal that
//! follows every change while the scope it was made in lives.
//!
//! # The platform half
//!
//! On Android the platform half is the Kotlin class `ConnectivityPlugin`, which the app's activity
//! lists. Elsewhere it is a half written in Rust over [`platform`], which the app registers with
//! `AppConfig::platform_half`. With none registered, [`connectivity`] answers
//! [`PluginError::Missing`] and [`watch`] stays `None`.
//!
//! Treat `Missing` and `None` as "not known", never as "offline".
//!
//! # What leaves the app
//!
//! Nothing. The request has no payload, and the reply and the events carry only the three values of
//! [`Connectivity`]: no network name, address or other identifier.
#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

pub mod platform;
mod wire;

use framebind_core::plugin::{CallHandle, Channel, PluginError};
use framebind_core::{Signal, signal};

/// The largest message on [`CHANNEL`], in bytes, either way. A larger one is
/// [`PluginError::TooLarge`].
pub const MAX_MESSAGE_BYTES: usize = 64;

/// The plugin's channel, `framebind.connectivity`, which is not sensitive. A platform half declares
/// the same name, `sensitive` flag and message limit.
pub const CHANNEL: Channel =
    Channel::plain("framebind.connectivity").max_message(MAX_MESSAGE_BYTES);

/// The state of the device's default network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Connectivity {
    /// The default network has internet access. On most platforms the system has checked it, so a
    /// captive portal reads false. False with no network.
    pub online: bool,
    /// The platform reports the network as metered: its data may cost the user.
    pub metered: bool,
    /// The kind of the default network; [`NetworkKind::None`] when there is none.
    pub kind: NetworkKind,
}

impl Connectivity {
    /// The fields are independent: `online` false with [`NetworkKind::Wifi`] is Wi-Fi without
    /// internet access.
    pub const fn new(online: bool, metered: bool, kind: NetworkKind) -> Connectivity {
        Connectivity {
            online,
            metered,
            kind,
        }
    }
}

/// The kind of the default network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NetworkKind {
    /// No default network.
    None,
    /// Wi-Fi.
    Wifi,
    /// A cellular network.
    Cellular,
    /// A wired network (Ethernet).
    Wired,
    /// Any other kind, or one the platform does not name. A VPN can read as this kind.
    Other,
}

/// Asks for the current state once.
///
/// `on_reply` runs once on the UI thread, with the state or a [`PluginError`]:
/// [`PluginError::Missing`] when no half is registered or the platform does not know the state,
/// [`PluginError::BadMessage`] for a reply that does not decode. The call belongs to the current
/// scope and is cancelled when it ends, as `Channel::call` says. Call it on the UI thread.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::call` does.
pub fn connectivity(
    on_reply: impl FnOnce(Result<Connectivity, PluginError>) + 'static,
) -> CallHandle {
    CHANNEL.call(wire::STATE, Vec::new(), move |reply| {
        on_reply(reply.and_then(|payload| wire::read_state(&payload)));
    })
}

/// A signal of the current state: `None` until the first answer, then the newest state.
///
/// It listens for change events and asks for the state once, so it is filled without waiting for a
/// change. An answer that arrives after a change never puts an older state back. The signal stays
/// `None` where no half is registered. It keeps its last value while the platform does not know the
/// state, though [`connectivity`] then answers [`PluginError::Missing`].
///
/// Call it once in a view's build, not in a handler: each call adds one listener. The signal
/// belongs to the current scope. The listener and the ask belong to the scope that
/// `Channel::listen` and `Channel::call` choose, which inside a handler is the scope the handler
/// was made in. Call it on the UI thread.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::listen` does.
pub fn watch() -> Signal<Option<Connectivity>> {
    let state = signal(None);
    CHANNEL.listen(move |event, payload| {
        if event != wire::CHANGED {
            return;
        }
        if let Ok(now) = wire::read_state(payload) {
            // Made in a handler, the signal may have ended before the listener.
            state.try_set(Some(now));
        }
    });
    CHANNEL.call(wire::STATE, Vec::new(), move |reply| {
        let Ok(now) = reply.and_then(|payload| wire::read_state(&payload)) else {
            return;
        };
        if state.try_get_untracked() == Some(None) {
            state.try_set(Some(now));
        }
    });
    state
}

#[cfg(test)]
mod tests;
