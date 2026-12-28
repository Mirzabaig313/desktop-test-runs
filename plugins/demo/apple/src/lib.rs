//! The demo plugin's platform half for iPhone, Mac Catalyst and macOS: a small example of a half
//! written in Rust. It serves the same channel as the Kotlin class `DemoPlugin`.
//!
//! Register one [`DemoHalf`] in the `app!` line, beside the Rust half `framebind_plugin_demo`:
//!
//! ```ignore
//! framebind_apple::app!(|| {
//!     use framebind_apple::AppConfig;
//!     use framebind_plugin_demo_apple::DemoHalf;
//!     AppConfig::new(root).platform_half(DemoHalf::new())
//! });
//! ```
//!
//! The app has to link UserNotifications itself. The crate's manifest names it under
//! `[package.metadata.framebind.apple]`.
//!
//! What the calls answer:
//!
//! - **`device_info`:** the model is the hardware's identifier (`iPhone17,1`, `Mac16,12`), not a
//!   name for people. The OS version is `27.3` or `27.3.1`. The app's version is the bundle's
//!   `CFBundleShortVersionString`, empty when there is none.
//! - **`access` and `request_access`:** whether the app may post notifications. It is `Denied`
//!   before the user was asked and `Blocked` after a refusal, as only the system's settings change
//!   that. It is never `NotDeclared`. `request_access` shows the system's dialog the first time and
//!   waits for the user, also after the call was cancelled. A program with no bundle identifier
//!   cannot post and gets `PluginError::Missing`.
//! - **`fail`, `slow` and the tick** are the shared engine's, the same on every platform.
//!
//! Nothing leaves the app, and nothing is logged. On other systems the crate builds, and its half
//! answers every call as with no half.
#![deny(unsafe_code)]
#![warn(missing_docs)]

mod half;
#[cfg(target_vendor = "apple")]
#[expect(
    unsafe_code,
    reason = "`sysctlbyname` and UserNotifications' authorization calls, declared by hand; the crate's only unsafe code"
)]
mod info;
mod source;

pub use half::DemoHalf;

#[cfg(test)]
mod tests;
