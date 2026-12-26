//! The window identity's checks, and its refusal at a desktop host's start.

use std::sync::Arc;

use super::super::{AppConfig, START_REFUSED_EXIT_CODE, ZeroOnFreeChoice, start_declared_app};
use super::{
    BAD_WINDOW_IDENTITY_LINE, MAX_APP_ID_BYTES, MAX_WINDOW_TITLE_BYTES, MIN_APP_ID_BYTES,
    WindowIdentity,
};
use crate::host::Log;
use crate::testing::{lines, recording_log};

/// The code [`event_loop`] returns, which no start-up step returns.
const LOOP_CODE: i32 = 7;

/// A stand-in event loop: it writes the identity of the config it got, or `identity=none`.
fn event_loop(config: AppConfig, errors: &Log) -> i32 {
    match config.window_identity() {
        Some(identity) => errors(&format!(
            "identity={}|{}",
            identity.title(),
            identity.app_id()
        )),
        None => errors("identity=none"),
    }
    LOOP_CODE
}

/// The code `start_declared_app` returns for `config`, and its info and error lines.
fn started(config: fn() -> AppConfig) -> (i32, Vec<String>, Vec<String>) {
    let (info_lines, info) = recording_log();
    let (error_lines, errors) = recording_log();
    let errors: Log = Arc::new(errors);
    let code = start_declared_app(config, ZeroOnFreeChoice::On, &info, &errors, event_loop);
    (code, lines(&info_lines), lines(&error_lines))
}

fn with_identity(title: &'static str, app_id: &'static str) -> AppConfig {
    AppConfig::new(framebind_gallery::gallery)
        .with_window_identity(WindowIdentity::new(title, app_id))
}

/// The outcome of a start the identity refused.
fn refused() -> (i32, Vec<String>, Vec<String>) {
    (
        START_REFUSED_EXIT_CODE,
        vec![],
        vec![BAD_WINDOW_IDENTITY_LINE.to_owned()],
    )
}

#[test]
fn a_good_identity_starts_the_app() {
    let config = || with_identity("Framebind Gallery", "dev.framebind.gallery");
    assert_eq!(
        started(config),
        (
            LOOP_CODE,
            vec![],
            vec!["identity=Framebind Gallery|dev.framebind.gallery".to_owned()]
        )
    );
}

#[test]
fn no_identity_keeps_the_file_name() {
    // No identity reaches the loop, so each host names the window after its program file.
    let plain = || AppConfig::new(framebind_gallery::gallery);
    assert_eq!(
        started(plain),
        (LOOP_CODE, vec![], vec!["identity=none".to_owned()])
    );
}

#[test]
fn a_title_with_an_ampersand_is_refused() {
    assert_eq!(
        started(|| with_identity("Notes & Keys", "dev.example.notes")),
        refused()
    );
}

#[test]
fn an_app_id_with_one_segment_is_refused() {
    assert_eq!(started(|| with_identity("Notes", "notes")), refused());
}

#[test]
fn an_app_id_segment_starting_with_a_digit_is_refused() {
    assert_eq!(
        started(|| with_identity("Notes", "dev.2example.notes")),
        refused()
    );
}

#[test]
fn a_fifty_one_byte_title_is_refused() {
    fn long() -> AppConfig {
        let title = "a".repeat(MAX_WINDOW_TITLE_BYTES + 1).leak();
        with_identity(title, "dev.example.notes")
    }
    assert_eq!(started(long), refused());
    let fifty = "a".repeat(MAX_WINDOW_TITLE_BYTES);
    assert!(WindowIdentity::is_title(&fifty));
}

#[test]
fn the_refusal_line_quotes_no_value() {
    let (_, info, errors) = started(|| with_identity("Secret<Title>", "dev.example.secret"));
    assert_eq!(errors, ["start_error=BadWindowIdentity"]);
    assert!(info.is_empty(), "{info:?}");
    let identity = WindowIdentity::new("Secret<Title>", "dev.example.secret");
    let debug = format!("{identity:?}");
    assert!(
        !debug.contains("Secret") && !debug.contains("example"),
        "{debug}"
    );
}

#[test]
fn the_apps_own_identity_is_kept_when_set() {
    let own = WindowIdentity::new("Own", "dev.example.own");
    let declared = WindowIdentity::new("Declared", "dev.example.declared");
    let config = AppConfig::new(framebind_gallery::gallery)
        .with_window_identity(own)
        .__with_declared_identity(Some(declared));
    assert_eq!(config.window_identity(), Some(own));
    let config =
        AppConfig::new(framebind_gallery::gallery).__with_declared_identity(Some(declared));
    assert_eq!(config.window_identity(), Some(declared));
    let config = AppConfig::new(framebind_gallery::gallery).__with_declared_identity(None);
    assert_eq!(config.window_identity(), None);
}

#[test]
fn titles_at_the_edges() {
    assert!(WindowIdentity::is_title("A"));
    assert!(WindowIdentity::is_title("Notes: a vault (v1) #2!"));
    for bad in [
        "",
        " Notes",
        "Notes ",
        "@Notes",
        "?Notes",
        "a<b",
        "a>b",
        "a\"b",
        "a'b",
        "a\\b",
        "tab\there",
        "caf\u{e9}",
        "line\nbreak",
    ] {
        assert!(!WindowIdentity::is_title(bad), "{bad:?}");
    }
}

#[test]
fn app_ids_at_the_edges() {
    assert!(WindowIdentity::is_app_id("a.b"));
    assert!(WindowIdentity::is_app_id("dev.framebind.gallery_2"));
    let longest = format!("a.{}", "b".repeat(MAX_APP_ID_BYTES - 2));
    assert_eq!(
        format!("{longest}.desktop").len(),
        255,
        "a file name's most"
    );
    assert!(WindowIdentity::is_app_id(&longest));
    let too_long = format!("a.{}", "b".repeat(MAX_APP_ID_BYTES - 1));
    for bad in [
        "ab",
        "a.",
        ".a.b",
        "a..b",
        "dev.example.",
        "dev.my-app",
        "dev._app",
        "dev.app id",
        "dev.caf\u{e9}",
        too_long.as_str(),
    ] {
        assert!(!WindowIdentity::is_app_id(bad), "{bad:?}");
    }
    assert_eq!(MIN_APP_ID_BYTES, "a.b".len());
}

#[test]
fn every_two_byte_app_id_is_refused() {
    assert!(WindowIdentity::is_app_id("a.b"));
    for first in 0..=u8::MAX {
        for second in 0..=u8::MAX {
            let bytes = [first, second];
            if let Ok(id) = std::str::from_utf8(&bytes) {
                assert!(!WindowIdentity::is_app_id(id), "{bytes:?}");
            }
        }
    }
}
