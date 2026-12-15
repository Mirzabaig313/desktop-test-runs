//! The Linux host's start: the app's config from its `app!` line, checked before anything runs.

use std::sync::Arc;

use framebind_host::app_config::{
    CLOSED_EXIT_CODE, START_REFUSED_EXIT_CODE, UNSUPPORTED_PLATFORM_EXIT_CODE,
};
use framebind_host::host::Log;
use framebind_host::testing::{lines, recording_log};
use framebind_host::{AppConfig, ZeroOnFreeChoice};

use super::{run, start};

fn plain() -> AppConfig {
    AppConfig::new(framebind_gallery::gallery)
}

fn panicking() -> AppConfig {
    panic!("the app's config panics")
}

/// Starts the host as `run` does, with recording logs: the exit code, the info lines and the
/// error lines.
fn started(config: fn() -> AppConfig, choice: ZeroOnFreeChoice) -> (i32, Vec<String>, Vec<String>) {
    let (info_lines, info) = recording_log();
    let (error_lines, errors) = recording_log();
    let errors: Log = Arc::new(errors);
    let code = start(config, choice, &info, &errors);
    (code, lines(&info_lines), lines(&error_lines))
}

/// What the event loop returns for a config that passed: the window's close on Linux, and the
/// unsupported code on a target with no Linux event loop.
fn loop_code() -> i32 {
    if cfg!(target_os = "linux") {
        CLOSED_EXIT_CODE
    } else {
        UNSUPPORTED_PLATFORM_EXIT_CODE
    }
}

#[test]
fn run_refuses_a_config_not_from_app() {
    let (code, info, errors) = started(plain, ZeroOnFreeChoice::NotDeclared);
    assert_eq!(code, START_REFUSED_EXIT_CODE);
    assert!(info.is_empty(), "{info:?}");
    assert_eq!(errors, ["render_error=AppNotDeclared"]);
}

#[test]
fn a_panicking_config_returns_the_start_up_code() {
    assert_eq!(
        run(panicking, ZeroOnFreeChoice::On),
        START_REFUSED_EXIT_CODE
    );
    let (code, _, errors) = started(panicking, ZeroOnFreeChoice::On);
    assert_eq!(code, START_REFUSED_EXIT_CODE);
    assert_eq!(errors, ["render_error=AppInit"]);
}

#[test]
fn a_declared_config_reaches_the_event_loop() {
    let (code, info, errors) = started(plain, ZeroOnFreeChoice::On);
    assert_eq!(code, loop_code());
    assert!(info.is_empty(), "{info:?}");
    let expected: &[&str] = if cfg!(target_os = "linux") {
        &[]
    } else {
        &["start_error=UnsupportedPlatform"]
    };
    assert_eq!(errors, expected);
}

#[test]
fn zeroing_off_starts_and_logs_its_line() {
    let (code, info, _) = started(plain, ZeroOnFreeChoice::Off);
    assert_eq!(code, loop_code());
    assert_eq!(info, ["zero_on_free=off"]);
}
