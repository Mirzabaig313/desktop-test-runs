//! The Linux host's start: the app's config from its `app!` line, checked before anything runs,
//! the lab channel's `display` key, and the log sink.

use std::process::Command;
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::PoisonError;

use framebind_host::app_config::{CLOSED_EXIT_CODE, START_REFUSED_EXIT_CODE};
use framebind_host::host::Log;
use framebind_host::lab_property::DisplayChoice;
use framebind_host::testing::{lines, recording_log};
use framebind_host::{AppConfig, ZeroOnFreeChoice};
use framebind_render::renderer_config::RendererConfig;

use super::{NO_DISPLAY_EXIT_CODE, X11_UNAVAILABLE_LINE, lab_config, open_display, run, start};
#[cfg(target_os = "linux")]
use super::{name_app, prepared};
#[cfg(target_os = "linux")]
use crate::test_support::{APP_ID, APP_ID_TURN, Home};

fn plain() -> AppConfig {
    AppConfig::new(framebind_gallery::gallery)
}

fn lab() -> AppConfig {
    plain().with_renderer(RendererConfig::new().with_lab_override(true))
}

fn panicking() -> AppConfig {
    panic!("the app's config panics")
}

/// The event loop of these tests: it runs nothing and reports a closed window.
fn closed_loop(config: AppConfig, _errors: &Log) -> i32 {
    drop(config);
    CLOSED_EXIT_CODE
}

/// Starts the host as `run` does, with recording logs and the closed loop: the exit code, the
/// info lines and the error lines.
fn started(config: fn() -> AppConfig, choice: ZeroOnFreeChoice) -> (i32, Vec<String>, Vec<String>) {
    let (info_lines, info) = recording_log();
    let (error_lines, errors) = recording_log();
    let errors: Log = Arc::new(errors);
    let code = start(config, choice, &info, &errors, closed_loop);
    (code, lines(&info_lines), lines(&error_lines))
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
    assert_eq!(code, CLOSED_EXIT_CODE);
    assert!(info.is_empty(), "{info:?}");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn zeroing_off_starts_and_logs_its_line() {
    let (code, info, _) = started(plain, ZeroOnFreeChoice::Off);
    assert_eq!(code, CLOSED_EXIT_CODE);
    assert_eq!(info, ["zero_on_free=off"]);
}

#[test]
fn the_lab_value_needs_the_override() {
    let (info_lines, info) = recording_log();
    let (_, display) = lab_config(
        plain(),
        || panic!("the variable is read for an app that did not allow it"),
        &info,
    );
    assert_eq!(display, None);
    let (_, display) = lab_config(lab(), || Some(b"display=x11".to_vec()), &info);
    assert_eq!(display, Some(DisplayChoice::X11));
    let (_, display) = lab_config(lab(), || None, &info);
    assert_eq!(display, None, "an unset variable");
    assert!(lines(&info_lines).is_empty());
}

#[test]
fn a_bad_lab_pair_is_counted_never_quoted() {
    let (info_lines, info) = recording_log();
    let (_, display) = lab_config(
        lab(),
        || Some(b"display=wayland,secret=hunter2".to_vec()),
        &info,
    );
    assert_eq!(display, Some(DisplayChoice::Wayland));
    assert_eq!(lines(&info_lines), ["warning=RendererProp count=1"]);
}

#[test]
fn x11_exits_with_the_no_display_code() {
    let (error_lines, errors) = recording_log();
    let errors: Log = Arc::new(errors);
    let code = open_display(
        lab(),
        || Some(b"display=x11".to_vec()),
        &|_| {},
        &errors,
        |_, _| panic!("X11 asked: Wayland is never started"),
    );
    assert_eq!(code, NO_DISPLAY_EXIT_CODE);
    assert_eq!(lines(&error_lines), [X11_UNAVAILABLE_LINE]);
}

#[test]
fn wayland_is_the_display_by_default() {
    let (error_lines, errors) = recording_log();
    let errors: Log = Arc::new(errors);
    for value in [None, Some(b"display=wayland".to_vec()), Some(b"x".to_vec())] {
        let code = open_display(lab(), || value, &|_| {}, &errors, closed_loop);
        assert_eq!(code, CLOSED_EXIT_CODE);
    }
    assert!(lines(&error_lines).is_empty());
}

/// The variable that makes this test binary, run again as a child, write the host's lines.
const CHILD: &str = "FRAMEBIND_LINUX_STDERR_CHILD";

#[test]
fn log_lines_reach_stderr_with_kinds_only() {
    if std::env::var_os(CHILD).is_some() {
        // The child: `run`'s own sinks, so the refusal goes to the process's standard error.
        assert_eq!(
            run(plain, ZeroOnFreeChoice::NotDeclared),
            START_REFUSED_EXIT_CODE
        );
        return;
    }
    let exe = std::env::current_exe().expect("the test binary's path");
    let output = Command::new(exe)
        .args([
            "--exact",
            "run::tests::log_lines_reach_stderr_with_kinds_only",
            "--test-threads=1",
        ])
        .env(CHILD, "1")
        .output()
        .expect("the test binary runs again");
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).expect("the lines are UTF-8");
    // Before it comes the page lock's line, with the limit of the machine.
    let after_the_lock = stderr
        .lines()
        .filter(|line| !line.starts_with("memlock_kib="));
    assert_eq!(
        after_the_lock.collect::<Vec<_>>(),
        ["render_error=AppNotDeclared"]
    );
    for line in stderr.lines() {
        let kinds_only = line.split(' ').all(|pair| {
            pair.split_once('=').is_some_and(|(key, value)| {
                !key.is_empty()
                    && key.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
        });
        assert!(kinds_only, "a fixed kind, not text: {line}");
    }
}

#[cfg(not(target_os = "linux"))]
#[test]
fn another_target_runs_no_event_loop() {
    use framebind_host::app_config::{UNSUPPORTED_PLATFORM_EXIT_CODE, UNSUPPORTED_PLATFORM_LINE};

    let (info_lines, info) = recording_log();
    let (error_lines, errors) = recording_log();
    let errors: Log = Arc::new(errors);
    let code = start(
        plain,
        ZeroOnFreeChoice::On,
        &info,
        &errors,
        super::event_loop,
    );
    assert_eq!(code, UNSUPPORTED_PLATFORM_EXIT_CODE);
    assert!(lines(&info_lines).is_empty());
    assert_eq!(lines(&error_lines), [UNSUPPORTED_PLATFORM_LINE]);
}

#[cfg(target_os = "linux")]
#[test]
fn the_identity_names_the_app_to_the_portal() {
    use framebind_host::app_config::WindowIdentity;

    let _turn = APP_ID_TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let before = framebind_portal::app_id();
    name_app(None);
    assert_eq!(framebind_portal::app_id(), before, "no identity, no id");
    name_app(Some(WindowIdentity::new("Host test", APP_ID)));
    assert_eq!(framebind_portal::app_id(), Some(APP_ID));
}

/// The smallest whole PNG: one white pixel.
#[cfg(target_os = "linux")]
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0:~\x9bU\0\0\0\nIDATx\x9cc\xf8\x0f\0\x01\x01\x01\0\xb18\xf6\x14\0\0\0\0IEND\xaeB`\x82";

#[cfg(target_os = "linux")]
#[test]
fn the_host_decodes_picture_files() {
    use framebind_core::image::ImageError;
    use framebind_core::{Image, ImageState};
    use framebind_host::driver::testing::pictures;

    let images = [PNG, &PNG[..PNG.len() - 1]]
        .map(|png| Image::from_static(png).expect("not empty"))
        .into();
    let input = crate::shell_input::LinuxInput::default();
    let adjust = |config| prepared(config, |_| None, &(Arc::new(|_: &str| {}) as Log));
    let (_, states) = pictures(crate::test_support::fonts(), images, input, adjust);
    let cut = ImageState::Failed(ImageError::Malformed);
    assert_eq!(states, [ImageState::Shown, cut]);
}

/// The steps of the start in the order they are written, where nothing but a real start runs them.
#[test]
fn the_start_prepares_the_app_first() {
    let source = include_str!("mod.rs");
    let (_, body) = source
        .split_once("#[cfg(target_os = \"linux\")]\nfn event_loop(")
        .expect("the event loop");
    let (body, _) = body.split_once("\n}").expect("its end");
    let at = |step: &str| {
        assert_eq!(body.matches(step).count(), 1, "one {step}");
        body.find(step)
    };
    let name = at("name_app(config.window_identity());");
    let prepare = at("let config = prepared(config, |name| std::env::var_os(name), errors);");
    let display = at("return open_display(\n        config,");
    assert!(name < prepare && prepare < display);
    assert!(prepare < at("crate::wayland::run(config, errors)"));
}

/// The settings of an app with an id open in the folder the host found and are saved there.
#[cfg(target_os = "linux")]
#[test]
fn settings_open_in_the_hosts_folder() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use framebind_core::BuildCx;
    use framebind_host::app_config::WindowIdentity;
    use framebind_host::driver::start_core;
    use framebind_settings::Settings;

    let home = Home::new();
    let opened = Rc::new(RefCell::new(None));
    let out = Rc::clone(&opened);
    let config = AppConfig::new(move || {
        *out.borrow_mut() = Some(Settings::open("app"));
        |cx: &mut BuildCx| cx.element()
    })
    .with_window_identity(WindowIdentity::new("Notes", "dev.example.notes"));
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let config = prepared(config, home.variable(), &log);
    drop(start_core(crate::test_support::fonts(), &log, config).expect("the app builds"));
    let settings = opened.take().expect("the root ran").expect("opened");
    settings.set_bool("dark", true).expect("a good key");
    std::thread::spawn(move || settings.flush())
        .join()
        .expect("no panic")
        .expect("saved");
    let state = home.path().join(".local/state/dev.example.notes");
    assert!(state.join("framebind-settings/app.settings").is_file());
    assert!(lines(&recorded).is_empty());
}

/// The portal's crate takes every id the start lets through.
#[cfg(target_os = "linux")]
#[test]
fn the_longest_app_id_fits_the_portal() {
    use framebind_host::app_config::MAX_APP_ID_BYTES;

    assert_eq!(MAX_APP_ID_BYTES, framebind_portal::MAX_APP_ID_BYTES);
}
