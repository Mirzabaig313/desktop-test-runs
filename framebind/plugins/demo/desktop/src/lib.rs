//! The demo plugin's platform half for Windows and Linux: a small example of a half written in
//! Rust. It serves the same channel as the Kotlin class `DemoPlugin`.
//!
//! Register one [`DemoHalf`] in the `app!` line, beside the Rust half `framebind_plugin_demo`:
//!
//! ```ignore
//! framebind_desktop::app!(|| {
//!     use framebind_desktop::AppConfig;
//!     use framebind_plugin_demo_desktop::DemoHalf;
//!     AppConfig::new(root).platform_half(DemoHalf::new(env!("CARGO_PKG_VERSION")))
//! });
//! ```
//!
//! What the calls answer:
//!
//! - **`device_info`:** the model is the name in the computer's firmware. The OS version is
//!   `VERSION_ID` of `os-release` on Linux (`24.04`, `41`) and `DisplayVersion` on Windows
//!   (`24H2`). The app's version is the one given to [`DemoHalf::new`]. A value the system does not
//!   have is empty.
//! - **`access` and `request_access`:** `Granted`, with no dialog, as neither system has a
//!   permission for posting notifications.
//! - **`fail`, `slow` and the tick** are the shared engine's, the same on every platform.
//!
//! Nothing leaves the app, and nothing is logged. On other systems the crate builds, and its half
//! answers every call as with no half.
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
