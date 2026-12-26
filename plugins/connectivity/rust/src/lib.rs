//! The connectivity plugin's Rust half: whether the device is online, whether the network is
//! metered, and its kind. A platform half answers on the same channel.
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
//! # Where no half is registered
//!
//! On Android the platform half is the Kotlin class `ConnectivityPlugin`, which the app's activity
//! lists. On any other platform it is a half written in Rust over [`platform`], which the app
//! registers with `AppConfig::platform_half`. With none registered, each host answers this way:
//!
//! - The Android host answers a call with [`PluginError::Missing`], and so does a test with no fake
//!   platform half: [`connectivity`] answers `Missing` and [`watch`] stays `None`.
//! - The Apple, Windows and Linux hosts queue the call with nothing to answer it: the callback of
//!   [`connectivity`] does not run and [`watch`] stays `None`.
//!
//! An app treats `Missing` and `None` as "not known", never as "offline".
//!
//! # What leaves the app
//!
//! Nothing: the plugin's request has no payload, and its reply and events carry only the three
//! values of [`Connectivity`], no network name, address or other identifier. The channel is not
//! sensitive.
//! The wire format is in `plugins/connectivity/wire-vectors.txt`, which this crate's tests read.
#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

pub mod platform;
mod wire;

use framebind_core::plugin::{CallHandle, Channel, PluginError};
use framebind_core::{Signal, signal};

/// The largest message on [`CHANNEL`], in bytes, either way: a message over it is
/// [`PluginError::TooLarge`]. Every message is three bytes or none. A platform half declares the
/// same limit.
pub const MAX_MESSAGE_BYTES: usize = 64;

/// The plugin's channel: `framebind.connectivity`, not sensitive, with [`MAX_MESSAGE_BYTES`] as
/// its message limit. A platform half declares the same name, `sensitive` flag and message
/// limit.
pub const CHANNEL: Channel =
    Channel::plain("framebind.connectivity").max_message(MAX_MESSAGE_BYTES);

/// The state of the device's default network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Connectivity {
    /// The default network has internet and the system has validated it. False with no network.
    pub online: bool,
    /// The platform reports the default network as metered: its data may cost the user.
    pub metered: bool,
    /// The kind of the default network; [`NetworkKind::None`] when there is none.
    pub kind: NetworkKind,
}

impl Connectivity {
    /// A state of these three values. The fields are independent: `online` false with
    /// [`NetworkKind::Wifi`] is a Wi-Fi network the system has not validated.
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
    /// A kind that none of the others names. On Android a network reported with a VPN transport
    /// alone, and none of Wi-Fi, cellular or wired under it, is this kind.
    Other,
}

/// Asks for the current state once. `on_reply` runs once on the UI thread with the state, or
/// with a [`PluginError`]: [`PluginError::Missing`] where the host answers a channel with no
/// registered half (see the crate docs), [`PluginError::BadMessage`] for a reply that is not
/// three bytes, has a flag byte other than 0 or 1, or a kind past 4. The call belongs to the
/// current scope and is cancelled when it ends, as `Channel::call` says. UI thread, inside the
/// runtime.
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
/// It listens for the platform half's change events on [`CHANNEL`] and asks for the state once,
/// so it is filled without waiting for a change. A change event always wins: the answer to the
/// first ask fills the signal only while it is still `None`, so an answer that arrives after a
/// change never puts an older state back. An event or an answer that does not decode leaves the
/// signal as it is. Where no half is registered the signal stays `None`. While the platform does
/// not know the state, no event comes and the signal keeps its last value, though a call of
/// [`connectivity`] then answers [`PluginError::Missing`].
///
/// The signal belongs to the current scope; the listener and the ask belong to the scope that
/// `Channel::listen` and `Channel::call` choose (inside a handler, the scope the handler was made
/// in) and stop when it ends. Call it once in a view's build, not in a handler: each call adds
/// one listener. UI thread, inside the runtime.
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
            // The signal may have ended before the listener (made in a handler): nothing to set.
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
