//! The Linux host, over `framebind-host`: an app reaches it through `framebind_desktop::app!`,
//! whose `fn main` calls [`run`] on Linux.
//!
//! The crate builds on every target, so its tests run on any machine: only the OS calls are
//! `cfg(target_os = "linux")`. Today it holds the start: the panic hook, the app's config from
//! its `app!` line and the start-up check, and on Linux the page lock's constants for the shared
//! kernel calls of `framebind_host::page_lock`, which no code installs today. The event loop is
//! empty, so on Linux [`run`] returns at once with the closed code.
//!
//! The crate has no `unsafe`: `unsafe_code` is denied at its root, and a module that needs an
//! OS call allows it on that module alone, with its reason.

#![deny(unsafe_code)]

#[cfg(target_os = "linux")]
mod page_lock;
mod run;

pub use run::run;
