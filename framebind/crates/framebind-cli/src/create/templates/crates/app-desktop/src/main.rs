//! The app as a program for Linux and Windows: `framebind-desktop` hosts it, and its `app!` line
//! writes `fn main`.
//!
//! `app!` names the root view and installs the `ZeroOnFree` allocator, so memory the app frees
//! is zeroed first and no secret stays in freed memory. The window's title and app id are in
//! `framebind-desktop.properties`.

// A release build on Windows opens no console window beside the app; a debug build keeps it for
// its log lines.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

framebind_desktop::app!(|| framebind_desktop::AppConfig::new({{crate_snake}}::app));
