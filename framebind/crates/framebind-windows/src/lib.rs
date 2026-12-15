//! The Windows host, over `framebind-host`: an app reaches it through `framebind_desktop::app!`,
//! whose `fn main` calls [`run`] on Windows.
//!
//! The crate builds on every target, so its pure parts are tested on any machine: only the OS
//! calls are `cfg(target_os = "windows")`. Today it holds the start: the panic hook, the app's
//! config from its `app!` line and the start-up check. The event loop is empty, so on Windows
//! [`run`] returns at once with the closed code.
//!
//! The decisions of a window are here as functions of plain numbers, reached by the tests only,
//! since no window opens:
//!
//! - `messages` decodes the window's pointer, wheel, key, character, size and DPI messages;
//! - `keys` maps virtual keys to the app's keys, and says who gets a key;
//! - `tsf_map` is the text store's lock bookkeeping, and its calls as keyboard edits;
//! - `clipboard` and `background` decide when a clip is cleared and when the app masks;
//! - `surface` is the Vulkan surface of a window.
//!
//! Its lines go to standard error. A release build linked for the `windows` subsystem has no
//! standard error, so there its lines and the panic hook's are lost.
//!
//! `unsafe_code` is denied at the crate root. The items of the Win32 surface (`surface`) allow it
//! on themselves, with the reason.

#![deny(unsafe_code)]

use std::sync::Arc;

use framebind_host::app_config::{start_declared_app, write_stderr_line};
use framebind_host::host::Log;
use framebind_host::{AppConfig, ZeroOnFreeChoice};

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only the tests reach it: the crate opens no window"
    )
)]
mod background;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only the tests reach it: the crate opens no window"
    )
)]
mod clipboard;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only the tests reach it: the crate opens no window"
    )
)]
mod keys;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only the tests reach it: the crate opens no window"
    )
)]
mod messages;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only the tests reach it: the crate opens no window"
    )
)]
mod surface;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only the tests reach it: the crate opens no window"
    )
)]
mod tsf_map;

#[cfg(test)]
mod tests;

/// The tests of this crate count heap operations over the system allocator.
#[cfg(test)]
#[global_allocator]
static COUNTING: framebind_host::testing::heap::Counting<std::alloc::System> =
    framebind_host::testing::heap::Counting::new(std::alloc::System);

/// Runs the app an `app!` line declared and returns the process's exit code: installs the panic
/// hook, takes the config from `config` with the line's `choice` and checks it, then runs the
/// event loop until the window closes. A refused start returns
/// [`START_REFUSED_EXIT_CODE`](framebind_host::app_config::START_REFUSED_EXIT_CODE) after one
/// fixed line.
pub fn run(config: fn() -> AppConfig, choice: ZeroOnFreeChoice) -> i32 {
    // Tests set no panic hook, since it would hide a failing test's message.
    #[cfg(not(test))]
    framebind_host::app_config::install_stderr_panic_hook();
    let errors: Log = Arc::new(write_stderr_line);
    start_declared_app(config, choice, &write_stderr_line, &errors, event_loop)
}

/// The event loop, empty: there is no window, surface or frame. It drops the config and reports a
/// closed window.
#[cfg(target_os = "windows")]
fn event_loop(config: AppConfig, _errors: &Log) -> i32 {
    drop(config);
    framebind_host::app_config::CLOSED_EXIT_CODE
}

/// A target with no Windows event loop: the crate builds there for the workspace's checks and its
/// tests only.
#[cfg(not(target_os = "windows"))]
fn event_loop(config: AppConfig, errors: &Log) -> i32 {
    use framebind_host::app_config::{UNSUPPORTED_PLATFORM_EXIT_CODE, UNSUPPORTED_PLATFORM_LINE};

    drop(config);
    errors(UNSUPPORTED_PLATFORM_LINE);
    UNSUPPORTED_PLATFORM_EXIT_CODE
}
