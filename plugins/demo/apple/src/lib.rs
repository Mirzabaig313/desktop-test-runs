//! The demo plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS): a small
//! example of a half written in Rust, as an outside author would write one. The twin of the
//! Kotlin class `DemoPlugin`, on the same channel.
//!
//! An app registers one [`DemoHalf`] in its `app!` line, beside the Rust half
//! `framebind_plugin_demo`, which asks:
//!
//! ```ignore
//! framebind_apple::app!(|| {
//!     use framebind_apple::AppConfig;
//!     use framebind_plugin_demo_apple::DemoHalf;
//!     AppConfig::new(root).platform_half(DemoHalf::new())
//! });
//! ```
//!
//! The app links UserNotifications itself: a static library's own link line does not reach the
//! `swiftc` link of an Apple app. The crate's manifest names it under
//! `[package.metadata.framebind.apple]`.
//!
//! What the calls answer on Apple systems:
//!
//! - **`device_info`:** the model is the hardware's identifier (`iPhone17,1`, `Mac16,12`), not a
//!   name for people; the OS version is `27.3` or `27.3.1`; the app's version is the bundle's
//!   `CFBundleShortVersionString`, empty in a program with none.
//! - **`access` and `request_access`:** whether the app may post notifications. Before the user was
//!   asked it is `Denied`, after a refusal `Blocked`, since only the system's settings change
//!   that. It is never `NotDeclared`: Apple has no manifest entry for it. `request_access` shows
//!   the system's dialog the first time and waits for the user on its own thread, also after the
//!   call was cancelled. A program with no bundle identifier cannot post, and is answered
//!   `PluginError::Missing`.
//! - **`fail`, `slow` and the tick** are the shared engine's, the same on every platform.
//!
//! What leaves the app: nothing. Nothing is logged.
//!
//! Off Apple systems the crate builds, and its half answers every call as with no half; its
//! tests, with a fake system, run on every host.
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
