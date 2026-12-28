//! The connectivity plugin's platform half for desktop systems. It reads the state for
//! `framebind-plugin-connectivity` on Linux from the desktop portal
//! (`org.freedesktop.portal.NetworkMonitor`, over the session bus) and on Windows from the network
//! connectivity hint (`GetNetworkConnectivityHint`).
//!
//! Register one [`ConnectivityHalf`] in the `app!` line, beside the Rust half
//! `framebind_plugin_connectivity`:
//!
//! ```ignore
//! framebind_desktop::app!(|| {
//!     use framebind_desktop::AppConfig;
//!     use framebind_plugin_connectivity_desktop::ConnectivityHalf;
//!     AppConfig::new(root).platform_half(ConnectivityHalf::new())
//! });
//! ```
//!
//! What the three values mean:
//!
//! - **`online`:** on Linux the portal's connectivity is "full network", on Windows the hint's
//!   level is "internet access". A captive portal reads offline on both, as on Android.
//! - **`metered`:** on Linux the portal's `metered`. On Windows the cost is fixed or variable, or
//!   the connection roams, is near its data limit or is over it.
//! - **`kind`:** on Linux `Other` for every network, as the portal names no kind. On Windows the
//!   type of the interface that carries the default route: Wi-Fi, wired (Ethernet), cellular
//!   (mobile broadband), else `Other`. A VPN's interface reads `Other` too.
//! - **No network** is always `online` false, `metered` false and kind `None`: on Linux no default
//!   route, on Windows the levels "none", "local access" and "hidden".
//!
//! When the state is not known, a call answers `PluginError::Missing` and no event goes out. It
//! never reads as offline. That is the case:
//!
//! - on Linux with no session bus, no portal, no answer within 2,000 ms, a portal that refuses (a
//!   sandbox with no network permission), or an answer of a wrong type, out of its range or at odds
//!   with itself;
//! - on Windows 10 before version 2004 (build 19041), which has no connectivity hint. An app that
//!   registers the half still starts there;
//! - while Windows says the level is unknown, as it can just after it started.
//!
//! While the app listens, a call answers the last report. Otherwise each call reads once. On Linux
//! a watch runs on one thread over a connection of its own. When the portal goes away the state is
//! not known until one is on the bus again. On Windows the system calls the half on its own
//! threads, at each change of the hint and of an IP route.
//!
//! The half needs no permission and no prompt. On Linux the portal sees on the session bus that the
//! app asked. Nothing else leaves the app: the half reads no network name or address and logs
//! nothing.
//!
//! On other systems the crate builds, and its half answers every call as with no half.
#![deny(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

mod half;
#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "Windows' connectivity hint, found at run time, and the default route's interface; the crate's only unsafe code"
)]
mod hint;
#[cfg(any(test, target_os = "windows"))]
mod hint_rules;
#[cfg(any(test, target_os = "windows"))]
mod hint_source;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(any(test, target_os = "linux"))]
mod portal_rules;

pub use half::ConnectivityHalf;
#[cfg(all(fuzzing, target_os = "linux"))]
#[doc(hidden)]
pub use portal::fuzz_entry;

#[cfg(test)]
mod tests;
