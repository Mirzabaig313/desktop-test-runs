//! The process's start on Linux: what `framebind_desktop::app!`'s `fn main` calls.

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

/// The exit code of a Linux app with no Vulkan device that presents to its window: the backend
/// did not start (`render_error=<kind>`).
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

/// The error line of `display=x11`.
#[cfg(any(test, all(target_os = "linux", feature = "lab")))]
pub(crate) const X11_UNAVAILABLE_LINE: &str = "start_error=X11Unavailable";

/// Runs the app an `app!` line declared and returns the process's exit code: installs the panic
/// hook, then on Linux the page lock, and turns core dumps off in a build without debug assertions
/// (`keep_memory_off_the_disk`), takes the config from `config` with the line's `choice` and checks
/// it, then opens the window and runs the event loop until it closes. A refused start returns
/// [`START_REFUSED_EXIT_CODE`](framebind_host::app_config::START_REFUSED_EXIT_CODE) after one
/// fixed line on standard error.
pub fn run(config: fn() -> AppConfig, choice: ZeroOnFreeChoice) -> i32 {
    // Tests set no panic hook, since it would hide a failing test's message.
    #[cfg(not(test))]
    framebind_host::app_config::install_stderr_panic_hook();
    #[cfg(target_os = "linux")]
    keep_memory_off_the_disk(!cfg!(debug_assertions), &write_stderr_line);
    let errors: Log = Arc::new(write_stderr_line);
    start(config, choice, &write_stderr_line, &errors, event_loop)
}

/// Before the app's own code runs, its config's included: the pages of its secret buffers stay out
/// of swap, and with `without_dumps` a crash leaves nothing of its memory on the disk
/// (`core_dumps`). The lines go to `info`.
#[cfg(target_os = "linux")]
fn keep_memory_off_the_disk(without_dumps: bool, info: &dyn Fn(&str)) {
    crate::page_lock::install(info);
    if without_dumps {
        crate::core_dumps::turn_off(info);
    }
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

/// Tells `framebind-portal` the app's id, `identity`'s, for every connection to the portal: the
/// plugins' halves' and the host's own. Before the first of them, so before the app is built. An app
/// with no identity has none, and the portal knows it by its own guess.
#[cfg(target_os = "linux")]
fn name_app(identity: Option<WindowIdentity>) {
    if let Some(identity) = identity {
        // The start checked the id by a rule that is narrower than the portal's
        // (`WindowIdentity::is_app_id`), and the process starts one app: no error is left.
        let _ = framebind_portal::set_app_id(identity.app_id());
    }
}

/// `config` with what this host gives the app before it is built: its own folders, by the variables
/// `variable` reads (`folders`; one line on `errors` when it gets none), and the decoder of its
/// picture files, in a build with the crate's `pictures` feature.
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

/// The event loop: the Wayland window, after the lab channel's display choice in a build with the
/// crate's `lab` feature. Without the feature no lab variable is read.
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
#[cfg(all(target_os = "linux", any(test, feature = "lab")))]
fn read_lab_variable() -> Option<Vec<u8>> {
    use std::os::unix::ffi::OsStringExt;

    std::env::var_os(lab_channel::LAB_VARIABLE).map(OsStringExt::into_vec)
}

/// Starts the display the lab channel names: Wayland through `wayland`, unless the value asks
/// for X11, which exits with [`NO_DISPLAY_EXIT_CODE`] after [`X11_UNAVAILABLE_LINE`].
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

/// `config` with the lab value applied, and the display it names (`lab_channel::lab_config`).
#[cfg(any(test, all(target_os = "linux", feature = "lab")))]
fn lab_config(
    config: AppConfig,
    read: impl FnOnce() -> Option<Vec<u8>>,
    info: &dyn Fn(&str),
) -> (AppConfig, Option<DisplayChoice>) {
    let (config, choices) = lab_channel::lab_config(config, read, info);
    (config, choices.display)
}
