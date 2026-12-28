//! The app as a program for Linux and Windows.
//!
//! `app!` writes `fn main`. It also zeroes memory that the app frees, so no secret stays there.

// A release for Windows opens no console window. A debug build keeps it for its log.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use framebind_desktop::{AppConfig, WindowIdentity};
use framebind_plugin_secure_store_desktop::SecureStoreHalf;

/// Names the app's folders and its passwords in the user's keyring. With another id the app finds
/// neither.
const APP_ID: &str = "dev.framebind.notes";

framebind_desktop::app!(|| {
    AppConfig::new(notes::app)
        .with_window_identity(WindowIdentity::new(notes::NAME, APP_ID))
        .with_min_window_size(360, 480)
        .platform_half(SecureStoreHalf::new(APP_ID).expect("APP_ID has the form of an app id"))
});
