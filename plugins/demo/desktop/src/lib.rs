//! The demo plugin's platform half for desktop systems (Windows and Linux): a small example of a
//! half written in Rust, as an outside author would write one. The twin of the Kotlin class
//! `DemoPlugin`, on the same channel.
//!
//! An app registers one [`DemoHalf`] in its `app!` line, beside the Rust half
//! `framebind_plugin_demo`, which asks. The line is the same on Windows and Linux:
//!
//! ```ignore
//! framebind_desktop::app!(|| {
//!     use framebind_desktop::AppConfig;
//!     use framebind_plugin_demo_desktop::DemoHalf;
//!     AppConfig::new(root).platform_half(DemoHalf::new(env!("CARGO_PKG_VERSION")))
//! });
//! ```
//!
//! What the calls answer on desktop systems:
//!
//! - **`device_info`:** the model as the computer's maker wrote it in its firmware; the OS version
//!   as the system names it, `VERSION_ID` of `os-release` on Linux (`24.04`, `41`) and
//!   `DisplayVersion` on Windows (`24H2`); and the app's version as the app gave it to
//!   [`DemoHalf::new`]. A value the system does not have is empty.
//! - **`access` and `request_access`:** `Granted`, with no dialog: neither system has a permission
//!   for posting notifications.
//! - **`fail`, `slow` and the tick** are the shared engine's, the same on every platform.
//!
//! What leaves the app: nothing. Nothing is logged.
//!
//! On other systems the crate builds, and its half answers every call as with no half.
#![deny(unsafe_code)]
#![warn(missing_docs)]

mod half;
#[cfg(any(test, target_os = "linux"))]
mod linux;
#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "`RegGetValueW`, for two texts of the registry; the crate's only unsafe code"
)]
mod registry;
mod source;
#[cfg(any(test, target_os = "windows"))]
mod windows_values;

pub use half::DemoHalf;

#[cfg(test)]
mod tests;
