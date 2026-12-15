//! The Windows host's start: the app's config from its `app!` line, checked before anything runs.

use framebind_host::app_config::{
    CLOSED_EXIT_CODE, START_REFUSED_EXIT_CODE, UNSUPPORTED_PLATFORM_EXIT_CODE,
};
use framebind_host::{AppConfig, ZeroOnFreeChoice};

use super::run;

fn plain() -> AppConfig {
    AppConfig::new(framebind_gallery::gallery)
}

fn panicking() -> AppConfig {
    panic!("the app's config panics")
}

#[test]
fn run_refuses_a_config_not_from_app() {
    assert_eq!(
        run(plain, ZeroOnFreeChoice::NotDeclared),
        START_REFUSED_EXIT_CODE
    );
}

#[test]
fn a_panicking_config_returns_the_start_up_code() {
    assert_eq!(
        run(panicking, ZeroOnFreeChoice::On),
        START_REFUSED_EXIT_CODE
    );
}

#[test]
fn a_declared_config_reaches_the_event_loop() {
    // The window's close on Windows, and the unsupported code on a target with no Windows event
    // loop.
    let loop_code = if cfg!(target_os = "windows") {
        CLOSED_EXIT_CODE
    } else {
        UNSUPPORTED_PLATFORM_EXIT_CODE
    };
    assert_eq!(run(plain, ZeroOnFreeChoice::On), loop_code);
    assert_eq!(run(plain, ZeroOnFreeChoice::Off), loop_code);
}
