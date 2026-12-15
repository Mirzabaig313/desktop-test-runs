//! The process's start on Linux: what `framebind_desktop::app!`'s `fn main` calls.

use std::sync::Arc;

use framebind_host::AppConfig;
use framebind_host::ZeroOnFreeChoice;
use framebind_host::app_config::{start_declared_app, write_stderr_line};
use framebind_host::host::Log;
use framebind_host::lab_property::{DisplayChoice, merge};

#[cfg(test)]
mod tests;

/// The environment variable that carries the lab channel on the desktops (desktop spec §4.4),
/// read only when the app allows the lab override. The value follows the lab property's rules:
/// at most 91 bytes of printable ASCII, known keys only, and a refused pair is counted on the
/// `warning=RendererProp count=<n>` line, never quoted.
#[cfg(target_os = "linux")]
const LAB_VARIABLE: &str = "FRAMEBIND_RENDERER";

/// The exit code of a Linux app with no Vulkan device that presents to its window: the backend
/// did not start (`render_error=<kind>`; desktop spec §6.5).
#[cfg(target_os = "linux")]
pub(crate) const NO_DEVICE_EXIT_CODE: i32 = 3;

/// The exit code of a Linux app with no display it can use: the Wayland connection failed or
/// was lost, the compositor lacks a global the window needs, or the lab channel asked for X11,
/// which this host does not run.
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
pub(crate) const NO_DISPLAY_EXIT_CODE: i32 = 4;

/// The exit code after a panic in a handler of the event loop closed the window: Rust's own
/// code for a process whose main thread panicked.
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
pub(crate) const DISPATCH_PANIC_EXIT_CODE: i32 = 101;

/// The error line of `display=x11`.
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
pub(crate) const X11_UNAVAILABLE_LINE: &str = "start_error=X11Unavailable";

/// Runs the app an `app!` line declared and returns the process's exit code: installs the panic
/// hook, takes the config from `config` with the line's `choice` and checks it, then opens the
/// window and runs the event loop until it closes. A refused start returns
/// [`START_REFUSED_EXIT_CODE`](framebind_host::app_config::START_REFUSED_EXIT_CODE) after one
/// fixed line on standard error.
pub fn run(config: fn() -> AppConfig, choice: ZeroOnFreeChoice) -> i32 {
    // Tests set no panic hook, since it would hide a failing test's message.
    #[cfg(not(test))]
    framebind_host::app_config::install_stderr_panic_hook();
    let errors: Log = Arc::new(write_stderr_line);
    start(config, choice, &write_stderr_line, &errors, event_loop)
}

/// `run` after the panic hook, with its logs and its event loop given, so tests record the
/// lines and run no window.
fn start(
    config: fn() -> AppConfig,
    choice: ZeroOnFreeChoice,
    info: &dyn Fn(&str),
    errors: &Log,
    event_loop: fn(AppConfig, &Log) -> i32,
) -> i32 {
    start_declared_app(config, choice, info, errors, event_loop)
}

/// The event loop: the lab channel's display choice, then the Wayland window.
#[cfg(target_os = "linux")]
fn event_loop(config: AppConfig, errors: &Log) -> i32 {
    open_display(
        config,
        read_lab_variable,
        &write_stderr_line,
        errors,
        crate::wayland::run,
    )
}

/// A target with no Linux event loop: the crate builds there for its tests only.
#[cfg(not(target_os = "linux"))]
fn event_loop(config: AppConfig, errors: &Log) -> i32 {
    use framebind_host::app_config::{UNSUPPORTED_PLATFORM_EXIT_CODE, UNSUPPORTED_PLATFORM_LINE};

    drop(config);
    errors(UNSUPPORTED_PLATFORM_LINE);
    UNSUPPORTED_PLATFORM_EXIT_CODE
}

/// The lab variable's bytes, `None` when it is unset. A value that is not valid in the
/// platform's encoding is read as its raw bytes, which the parser refuses outside printable
/// ASCII.
#[cfg(target_os = "linux")]
fn read_lab_variable() -> Option<Vec<u8>> {
    use std::os::unix::ffi::OsStringExt;

    std::env::var_os(LAB_VARIABLE).map(OsStringExt::into_vec)
}

/// Starts the display the lab channel names: Wayland through `wayland`, unless the value asks
/// for X11, which exits with [`NO_DISPLAY_EXIT_CODE`] after [`X11_UNAVAILABLE_LINE`].
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
fn open_display(
    config: AppConfig,
    read: impl FnOnce() -> Option<Vec<u8>>,
    info: &dyn Fn(&str),
    errors: &Log,
    wayland: fn(AppConfig, &Log) -> i32,
) -> i32 {
    let (config, display) = lab_config(config, read, info);
    match display {
        Some(DisplayChoice::X11) => {
            drop(config);
            errors(X11_UNAVAILABLE_LINE);
            NO_DISPLAY_EXIT_CODE
        }
        Some(DisplayChoice::Wayland) | None => wayland(config, errors),
    }
}

/// `config` with the lab value applied, and the display it names. `read` runs only for an app
/// that allows the lab override; an unset variable is an empty value. Ignored pairs go to
/// `info` as one count (`AppConfig::apply_lab_property`).
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
fn lab_config(
    config: AppConfig,
    read: impl FnOnce() -> Option<Vec<u8>>,
    info: &dyn Fn(&str),
) -> (AppConfig, Option<DisplayChoice>) {
    if !config.renderer().allows_lab_override() {
        return (config, None);
    }
    let value = read().unwrap_or_default();
    // `apply_lab_property` drops the desktop keys, so the display is read from the merge.
    let display = merge(config.renderer(), &value).display;
    (config.apply_lab_property(&value, info), display)
}
