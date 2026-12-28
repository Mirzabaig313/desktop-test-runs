//! The connectivity plugin's platform half for iPhone, Mac Catalyst and macOS. It reads the state
//! for `framebind-plugin-connectivity` from Network framework's path monitor (`nw_path_monitor`).
//!
//! Register one [`ConnectivityHalf`] in the `app!` line, beside the Rust half
//! `framebind_plugin_connectivity`:
//!
//! ```ignore
//! framebind_apple::app!(|| {
//!     use framebind_apple::AppConfig;
//!     use framebind_plugin_connectivity_apple::ConnectivityHalf;
//!     AppConfig::new(root).platform_half(ConnectivityHalf::new())
//! });
//! ```
//!
//! The app has to link Network framework itself. The crate's manifest names it under
//! `[package.metadata.framebind.apple]`.
//!
//! What the three values mean on Apple systems:
//!
//! - **`online`:** the system has a usable route (`nw_path_status_satisfied`). Apple has no flag
//!   for a validated network, so Wi-Fi behind a captive portal reads online, where Android reads it
//!   offline. A network that only a connection attempt would bring up
//!   (`nw_path_status_satisfiable`) reads offline.
//! - **`metered`:** the path is expensive (a cellular network, for example) or constrained (Low
//!   Data Mode).
//! - **`kind`:** the first of Wi-Fi, cellular and wired that the path uses, else `Other`. A VPN
//!   reads as the network beneath it only when the system lists that network's interface on the
//!   path, and as `Other` when it lists the VPN's alone. Which of the two it does is not verified.
//! - **Offline** is always `online` false, `metered` false and kind `None`.
//!
//! While the app listens, one path monitor runs and a call answers its last path. Otherwise each
//! call starts a monitor and waits at most 2,000 ms for its first path. With no path in that time,
//! or one with an invalid status, the state is not known: a call answers `PluginError::Missing` and
//! no event goes out.
//!
//! The half needs no permission, no entitlement and no prompt. Nothing leaves the app: it reads no
//! network name, address or interface name, and logs nothing.
//!
//! On other systems the crate builds, and its half answers every call as with no half.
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
