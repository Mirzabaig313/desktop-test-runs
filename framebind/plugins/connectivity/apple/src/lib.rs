//! The connectivity plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS):
//! the state of `framebind-plugin-connectivity` read from Network framework's path monitor
//! (`nw_path_monitor`). The twin of the Kotlin class `ConnectivityPlugin`, on the same channel
//! and wire.
//!
//! An app registers one [`ConnectivityHalf`] in its `app!` line, beside the Rust half
//! `framebind_plugin_connectivity`, which asks:
//!
//! ```ignore
//! framebind_apple::app!(|| {
//!     use framebind_apple::AppConfig;
//!     use framebind_plugin_connectivity_apple::ConnectivityHalf;
//!     AppConfig::new(root).platform_half(ConnectivityHalf::new())
//! });
//! ```
//!
//! The app links Network framework itself: a static library's own link line does not reach the
//! `swiftc` link of an Apple app. The crate's manifest names it under
//! `[package.metadata.framebind.apple]`.
//!
//! What the three values mean on Apple systems:
//!
//! - **`online`:** the system has a usable route (`nw_path_status_satisfied`). Apple has no flag
//!   for a validated network, so a captive portal's Wi-Fi with a route reads online, where
//!   Android reads it offline. A network that only a connection attempt would bring up
//!   (`nw_path_status_satisfiable`) reads offline.
//! - **`metered`:** the path is expensive (a cellular network, say) or constrained (Low
//!   Data Mode).
//! - **`kind`:** the first of Wi-Fi, cellular and wired that the path uses, else `Other`. A VPN's
//!   path reads the network beneath only when the system lists that network's interface on the
//!   path, and `Other` when it lists the VPN's alone. Which of the two it does is not verified.
//! - **Offline** is always `online` false, `metered` false and kind `None`, as Android with no
//!   default network. A path whose status is none of the three the system names for a valid path
//!   is "not known": a call answers `PluginError::Missing` and no event goes out.
//!
//! While the app listens, one path monitor runs and a call answers its last path. Otherwise each
//! call starts a monitor, waits at most 2,000 ms for its first path and ends it; with no path in
//! that time the answer is `PluginError::Missing`, "not known", never "offline".
//!
//! The half needs no permission, no entitlement and no prompt. Nothing leaves the app: it reads
//! no network name, address or interface name, and logs nothing.
//!
//! Off Apple systems the crate builds, and its half answers every call as with no half; its
//! tests, with a fake monitor, run on every host.
#![deny(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

mod half;
#[cfg(target_vendor = "apple")]
#[expect(
    unsafe_code,
    reason = "Network framework's path monitor and its dispatch queue, declared by hand; the crate's only unsafe code"
)]
mod path;
mod reading;
mod source;

pub use half::ConnectivityHalf;

#[cfg(test)]
mod tests;
