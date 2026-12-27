//! The Windows host, over `framebind-host`: an app reaches it through `framebind_desktop::app!`,
//! whose `fn main` calls [`run`] on Windows.
//!
//! The crate builds on every target, so its pure parts are tested on any machine: only the OS
//! calls are `cfg(target_os = "windows")`. [`run`] holds the start: the panic hook, the app's
//! config from its `app!` line and the start-up check; then `start` opens the app's window and
//! runs it until it closes.
//!
//! - `start` is the start's steps, the window's title, the process's app id, the app's own folders
//!   and the lab channel's backend;
//! - `window` is the window, its state, its close path and the app's client of it
//!   (`window::adapter`, over the desktop driver). Its module docs describe the seam
//!   (`WindowClient`), and which calls of Windows run the window procedure;
//! - `input` is the shell's input beside the driver;
//! - `tsf` is text input through the Text Services Framework: the text store's bookkeeping and
//!   methods, the focus with secure entry, and the keys offered to the text services;
//! - `held_backend` is the backend the close drops on the render thread before it joins it;
//! - `event_loop` is the one wait over the wake event, the deadline timer and the messages, and
//!   `wake` the latch that makes several wakes one;
//! - `vsync` is the thread that ticks with the compositor, while a tick is asked for;
//! - `fonts` is the system's fonts, through DirectWrite;
//! - `settings` is the system's settings the app's `Env` follows; `security` the window's
//!   capture exclusion, title bar and `limit=` lines by build;
//! - `check` is the check run (`--check`), and `log_sink` where every line goes.
//!
//! And its decisions as functions of plain numbers:
//!
//! - `messages` decodes the window's pointer, wheel, key, character, size, DPI and focus
//!   messages;
//! - `keys` maps virtual keys to the app's keys, and says who gets a key;
//! - `tsf_map` is the text store's lock bookkeeping, and its calls as keyboard edits;
//! - `clipboard` decides when a clip is cleared and which formats a copy places, and carries the
//!   copy, the clear and the paste out (`clipboard::service`); `background` decides when the app
//!   masks;
//! - `surface` is the Vulkan surface of a window, and makes its Vulkan backend;
//! - `backend_choice` is the order the backends are tried in, and the lines it logs.
//!
//! Its lines go to standard error when the process has one, and to the debugger's output always
//! (`log_sink`), the panic hook's too.
//!
//! `unsafe_code` is denied at the crate root. The items of the Win32 surface (`surface`) allow it
//! on themselves, with the reason, and so do the modules that call Windows: `window::win32`,
//! `event_loop::waits`, `vsync::clock`, of `fonts` `direct_write`, `probe_text` and `files`,
//! `log_sink::output`, `start::win32`, `start::known_folder`, `clipboard::win32`, `security::win32`,
//! `settings::win32`, `tsf::win32` and `accessibility::win32`.

#![deny(unsafe_code)]

use std::sync::Arc;

use framebind_host::app_config::start_declared_app;
use framebind_host::host::Log;
use framebind_host::{AppConfig, ZeroOnFreeChoice};

#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod accessibility;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod backend_choice;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod background;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod check;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod clipboard;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod event_loop;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod fonts;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod held_backend;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod input;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod keys;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod log_sink;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod manipulation;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod messages;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod security;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod settings;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod start;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod surface;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod tsf;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod tsf_map;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod vsync;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod wake;
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "reached by the Windows start and the tests only")
)]
mod window;

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

/// The tests of this crate count heap operations over the system allocator, and, while
/// `free_spy::watch` runs, the blocks freed holding a marker text.
#[cfg(test)]
#[global_allocator]
static COUNTING: framebind_host::testing::heap::Counting<framebind_test::free_spy::FreeSpy> =
    framebind_host::testing::heap::Counting::new(framebind_test::free_spy::FreeSpy);

/// Runs the app an `app!` line declared and returns the process's exit code: installs the panic
/// hook, takes the config from `config` with the line's `choice` and checks it, then opens the
/// window and runs the event loop until it closes. A refused start returns
/// [`START_REFUSED_EXIT_CODE`](framebind_host::app_config::START_REFUSED_EXIT_CODE) after one
/// fixed line. Every line goes where `log_sink` writes.
pub fn run(config: fn() -> AppConfig, choice: ZeroOnFreeChoice) -> i32 {
    // Tests set no panic hook, since it would hide a failing test's message.
    #[cfg(not(test))]
    log_sink::install_panic_hook();
    let errors: Log = Arc::new(log_sink::write_line);
    start_declared_app(config, choice, &log_sink::write_line, &errors, event_loop)
}

/// The event loop: the app's window until it closes (`start`).
#[cfg(target_os = "windows")]
fn event_loop(config: AppConfig, errors: &Log) -> i32 {
    start::win32::start(config, errors)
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
