//! The start of the process on Linux.

#[cfg(target_os = "linux")]
use std::ffi::OsString;
use std::sync::Arc;

use framebind_host::AppConfig;
use framebind_host::ZeroOnFreeChoice;
#[cfg(target_os = "linux")]
use framebind_host::app_config::WindowIdentity;
use framebind_host::app_config::{start_declared_app, write_stderr_line};
#[cfg(target_os = "linux")]
use framebind_host::app_folders::with_app_folders;
#[cfg(any(test, all(target_os = "linux", feature = "lab")))]
use framebind_host::driver::lab_channel;
use framebind_host::host::Log;
#[cfg(any(test, all(target_os = "linux", feature = "lab")))]
use framebind_host::lab_property::DisplayChoice;

#[cfg(target_os = "linux")]
mod folders;
#[cfg(test)]
mod tests;

/// The exit code when no Vulkan device can present to the window.
#[cfg(target_os = "linux")]
pub(crate) const NO_DEVICE_EXIT_CODE: i32 = 3;

/// The exit code when there is no usable display: no Wayland connection, or a compositor without a
/// global the window needs.
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "reached only by the Linux event loop and the tests"
    )
)]
pub(crate) const NO_DISPLAY_EXIT_CODE: i32 = 4;

/// Logged for `display=x11` in a lab build.
#[cfg(any(test, all(target_os = "linux", feature = "lab")))]
pub(crate) const X11_UNAVAILABLE_LINE: &str = "start_error=X11Unavailable";

/// Runs an app until its window closes and returns the process's exit code.
/// `framebind_desktop::app!` calls it.
///
/// If the app's configuration is refused, it writes one line to standard error and returns
/// [`START_REFUSED_EXIT_CODE`](framebind_host::app_config::START_REFUSED_EXIT_CODE).
pub fn run(config: fn() -> AppConfig, choice: ZeroOnFreeChoice) -> i32 {
    // It would hide a failing test's message.
    #[cfg(not(test))]
    framebind_host::app_config::install_stderr_panic_hook();
    #[cfg(target_os = "linux")]
    keep_memory_off_the_disk(!cfg!(debug_assertions), &write_stderr_line);
    let errors: Log = Arc::new(write_stderr_line);
    start_declared_app(config, choice, &write_stderr_line, &errors, event_loop)
}

/// Runs before any code of the app: keeps secret buffers out of swap and, with `without_dumps`,
/// memory out of core dumps.
#[cfg(target_os = "linux")]
fn keep_memory_off_the_disk(without_dumps: bool, info: &dyn Fn(&str)) {
    crate::page_lock::install(info);
    if without_dumps {
        crate::core_dumps::turn_off(info);
    }
}

/// Tells the portal the app's id. Must run before the first connection to it, so before the app is
/// built.
#[cfg(target_os = "linux")]
fn name_app(identity: Option<WindowIdentity>) {
    if let Some(identity) = identity {
        // Cannot fail: the id was checked by a stricter rule, and a process starts one app.
        let _ = framebind_portal::set_app_id(identity.app_id());
    }
}

/// Adds the app's own folders and, with the `pictures` feature, the picture decoder.
#[cfg(target_os = "linux")]
fn prepared(
    config: AppConfig,
    variable: impl Fn(&str) -> Option<OsString>,
    errors: &Log,
) -> AppConfig {
    let config = with_app_folders(
        config,
        |app_id| folders::own_folders(app_id, variable),
        errors,
    );
    #[cfg(any(test, feature = "pictures"))]
    let config = config.__with_image_decoder(Arc::new(framebind_image_decoder::RustDecoder::new()));
    config
}

#[cfg(target_os = "linux")]
fn event_loop(config: AppConfig, errors: &Log) -> i32 {
    name_app(config.window_identity());
    if config.allows_core_dumps() {
        crate::core_dumps::allow();
    }
    let config = prepared(config, |name| std::env::var_os(name), errors);
    #[cfg(any(test, feature = "lab"))]
    return open_display(
        config,
        read_lab_variable,
        &write_stderr_line,
        errors,
        crate::wayland::run,
    );
    #[cfg(not(any(test, feature = "lab")))]
    crate::wayland::run(config, errors)
}

/// The crate builds on other targets for its tests only.
#[cfg(not(target_os = "linux"))]
fn event_loop(config: AppConfig, errors: &Log) -> i32 {
    use framebind_host::app_config::{UNSUPPORTED_PLATFORM_EXIT_CODE, UNSUPPORTED_PLATFORM_LINE};

    drop(config);
    errors(UNSUPPORTED_PLATFORM_LINE);
    UNSUPPORTED_PLATFORM_EXIT_CODE
}

/// The raw bytes of the lab variable. The parser refuses anything but printable ASCII.
#[cfg(all(target_os = "linux", any(test, feature = "lab")))]
fn read_lab_variable() -> Option<Vec<u8>> {
    use std::os::unix::ffi::OsStringExt;

    std::env::var_os(lab_channel::LAB_VARIABLE).map(OsStringExt::into_vec)
}

/// Starts Wayland, unless the lab variable asks for X11, which this host does not have.
#[cfg(any(test, all(target_os = "linux", feature = "lab")))]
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

#[cfg(any(test, all(target_os = "linux", feature = "lab")))]
fn lab_config(
    config: AppConfig,
    read: impl FnOnce() -> Option<Vec<u8>>,
    info: &dyn Fn(&str),
) -> (AppConfig, Option<DisplayChoice>) {
    let (config, choices) = lab_channel::lab_config(config, read, info);
    (config, choices.display)
}
