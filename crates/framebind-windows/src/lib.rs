//! The Windows host. An app reaches it through `framebind_desktop::app!`, whose `fn main` calls
//! [`run`] on Windows.
//!
//! The crate builds on every target, so the parts without OS calls are tested on any machine. The
//! OS calls are `cfg(target_os = "windows")`.
//!
//! `window` is the place to start reading: it describes how messages reach the app, and which calls
//! of Windows call the window procedure again.

#![deny(unsafe_code)]
#![cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]

use std::sync::Arc;

use framebind_host::app_config::start_declared_app;
use framebind_host::host::Log;
use framebind_host::{AppConfig, ZeroOnFreeChoice};

mod accessibility;
mod backend_choice;
mod background;
mod check;
mod clipboard;
mod event_loop;
mod fonts;
mod held_backend;
mod input;
mod keys;
mod log_sink;
mod manipulation;
mod messages;
mod security;
mod settings;
mod start;
mod surface;
mod tsf;
mod tsf_map;
mod vsync;
mod wake;
mod window;

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

/// Counts the tests' heap operations and finds freed blocks that still hold a marker text.
#[cfg(test)]
#[global_allocator]
static COUNTING: framebind_host::testing::heap::Counting<framebind_test::free_spy::FreeSpy> =
    framebind_host::testing::heap::Counting::new(framebind_test::free_spy::FreeSpy);

/// Runs the app that an `app!` line declared until its window closes, and returns the process's
/// exit code. A refused start logs one line and returns
/// [`START_REFUSED_EXIT_CODE`](framebind_host::app_config::START_REFUSED_EXIT_CODE).
pub fn run(config: fn() -> AppConfig, choice: ZeroOnFreeChoice) -> i32 {
    // The hook would hide a failing test's message.
    #[cfg(not(test))]
    log_sink::install_panic_hook();
    let errors: Log = Arc::new(log_sink::write_line);
    start_declared_app(config, choice, &log_sink::write_line, &errors, event_loop)
}

#[cfg(target_os = "windows")]
fn event_loop(config: AppConfig, errors: &Log) -> i32 {
    start::win32::start(config, errors)
}

/// Other targets build the crate for its checks and tests only.
#[cfg(not(target_os = "windows"))]
fn event_loop(config: AppConfig, errors: &Log) -> i32 {
    use framebind_host::app_config::{UNSUPPORTED_PLATFORM_EXIT_CODE, UNSUPPORTED_PLATFORM_LINE};

    drop(config);
    errors(UNSUPPORTED_PLATFORM_LINE);
    UNSUPPORTED_PLATFORM_EXIT_CODE
}
