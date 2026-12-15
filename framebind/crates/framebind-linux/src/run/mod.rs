//! The process's start on Linux: what `framebind_desktop::app!`'s `fn main` calls.

use std::sync::Arc;

use framebind_host::app_config::{start_declared_app, write_stderr_line};
use framebind_host::host::Log;
use framebind_host::{AppConfig, ZeroOnFreeChoice};

#[cfg(test)]
mod tests;

/// Runs the app an `app!` line declared and returns the process's exit code: installs the panic
/// hook, takes the config from `config` with the line's `choice` and checks it, then runs the
/// event loop until the window closes. A refused start returns
/// [`START_REFUSED_EXIT_CODE`](framebind_host::app_config::START_REFUSED_EXIT_CODE) after one
/// fixed line on standard error.
pub fn run(config: fn() -> AppConfig, choice: ZeroOnFreeChoice) -> i32 {
    // Tests set no panic hook, since it would hide a failing test's message.
    #[cfg(not(test))]
    framebind_host::app_config::install_stderr_panic_hook();
    let errors: Log = Arc::new(write_stderr_line);
    start(config, choice, &write_stderr_line, &errors)
}

/// `run` after the panic hook, with its logs given, so tests record the lines.
fn start(
    config: fn() -> AppConfig,
    choice: ZeroOnFreeChoice,
    info: &dyn Fn(&str),
    errors: &Log,
) -> i32 {
    start_declared_app(config, choice, info, errors, event_loop)
}

/// The event loop, empty: there is no window, surface or frame. It drops the config and reports a
/// closed window.
#[cfg(target_os = "linux")]
fn event_loop(config: AppConfig, _errors: &Log) -> i32 {
    drop(config);
    framebind_host::app_config::CLOSED_EXIT_CODE
}

/// A target with no Linux event loop: the crate builds there for its tests only.
#[cfg(not(target_os = "linux"))]
fn event_loop(config: AppConfig, errors: &Log) -> i32 {
    use framebind_host::app_config::{UNSUPPORTED_PLATFORM_EXIT_CODE, UNSUPPORTED_PLATFORM_LINE};

    drop(config);
    errors(UNSUPPORTED_PLATFORM_LINE);
    UNSUPPORTED_PLATFORM_EXIT_CODE
}
