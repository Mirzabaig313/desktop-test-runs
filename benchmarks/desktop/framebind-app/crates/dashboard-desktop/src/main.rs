//! The app as a program for Linux and Windows. The window's title and the app id are in
//! `framebind-desktop.properties`.
//!
//! `app!` names the root view. It also zeroes memory that the app frees, so no secret stays there.

// A release for Windows opens no console window. A debug build keeps it for its log.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

framebind_desktop::app!(|| {
    framebind_desktop::AppConfig::new(dashboard::app).with_window_size(1200, 800)
});
