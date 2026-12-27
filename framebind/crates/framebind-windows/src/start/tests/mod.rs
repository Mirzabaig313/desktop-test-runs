//! The window's title, the process's app id and the lab channel's backend.

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

use framebind_host::AppConfig;
use framebind_host::app_config::WindowIdentity;
use framebind_host::driver::BackendChoice;
use framebind_host::host::Log;
use framebind_host::testing::{lines, recording_log};
use framebind_render::renderer_config::RendererConfig;

use super::{apartment_entered, lab_config, name_process, window_title};

#[test]
fn the_title_is_the_programs_name() {
    let program = Path::new("C:/Apps/framebind-gallery-desktop.exe");
    assert_eq!(
        window_title(None, Some(program)),
        "framebind-gallery-desktop"
    );
}

#[test]
fn the_window_title_is_the_identity() {
    let program = Path::new("C:/Apps/framebind-gallery-desktop.exe");
    let identity = WindowIdentity::new("Framebind Gallery", "dev.framebind.gallery");
    assert_eq!(
        window_title(Some(identity), Some(program)),
        "Framebind Gallery"
    );
}

#[test]
fn a_bad_identity_is_never_the_title() {
    let program = Path::new("C:/Apps/framebind-gallery-desktop.exe");
    let bad = WindowIdentity::new("A & B", "dev.framebind.gallery");
    assert_eq!(
        window_title(Some(bad), Some(program)),
        "framebind-gallery-desktop"
    );
}

#[test]
fn a_program_with_no_name_gets_the_fallback() {
    assert_eq!(window_title(None, None), "Framebind");
    assert_eq!(window_title(None, Some(Path::new("/"))), "Framebind");
}

/// The ids [`name_process`] handed over for the app id `app_id`, and its lines. `taken` is what
/// Windows answers.
fn named(app_id: Option<&'static str>, taken: bool) -> (Vec<String>, Vec<String>) {
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let asked = RefCell::new(Vec::new());
    let set = |id: &str| {
        asked.borrow_mut().push(id.to_owned());
        taken
    };
    name_process(app_id.map(|id| WindowIdentity::new("Notes", id)), set, &log);
    (asked.into_inner(), lines(&recorded))
}

#[test]
fn the_process_gets_the_apps_id() {
    let (asked, logged) = named(Some("dev.example.Notes_2"), true);
    assert_eq!(asked, ["dev.example.Notes_2"]);
    assert!(logged.is_empty(), "{logged:?}");
}

#[test]
fn an_id_windows_takes_not_is_not_given() {
    const FULL: &str = concat!(
        "dev.",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    );
    const LONG: &str = concat!(
        "dev.",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbc",
    );
    assert_eq!((FULL.len(), LONG.len()), (128, 129));
    assert_eq!(named(Some(FULL), true).0, [FULL]);
    let (asked, logged) = named(Some(LONG), true);
    assert!(asked.is_empty(), "too long for Windows");
    assert_eq!(logged, ["limit=app_id"], "without the id");
    let none = (Vec::new(), Vec::new());
    for id in [None, Some("dev.my notes"), Some("notes"), Some("")] {
        assert_eq!(named(id, false), none, "no call and no line");
    }
}

#[test]
fn a_refused_app_id_leaves_one_fixed_line() {
    let (asked, logged) = named(Some("dev.example.notes"), false);
    assert_eq!(asked.len(), 1, "one try");
    assert_eq!(logged, ["warning=AppId"], "without the id");
}

/// The steps of the start in the order they are written: only Windows runs them.
#[test]
fn the_start_names_the_process_first() {
    let source = include_str!("../win32.rs");
    let (_, body) = source
        .split_once("pub(crate) fn start(config: AppConfig, errors: &Log) -> i32 {")
        .expect("the start");
    let (body, _) = body.split_once("\n}").expect("its end");
    let steps = [
        "if !declare_dpi_awareness() {",
        "name_process(config.window_identity(), set_process_app_id, errors);",
        "let config = prepared(config, errors);",
        "window_title(",
        "run_window(config, errors, &title, check)",
    ];
    let places = steps.map(|step| {
        assert_eq!(body.matches(step).count(), 1, "one {step}");
        body.find(step)
    });
    assert!(places.is_sorted(), "{places:?}");
}

fn lab_app() -> AppConfig {
    AppConfig::new(framebind_gallery::gallery)
        .with_renderer(RendererConfig::new().with_lab_override(true))
}

#[test]
fn the_lab_value_names_the_backend() {
    let (recorded, info) = recording_log();
    let read = || Some(b"backend=vulkan".to_vec());
    let (_, backend) = lab_config(lab_app(), read, &info);
    assert_eq!(backend, Some(BackendChoice::Vulkan));
    assert!(lines(&recorded).is_empty());
}

#[test]
fn an_app_without_the_override_never_reads_it() {
    let (_, info) = recording_log();
    let plain = AppConfig::new(framebind_gallery::gallery);
    let read = || -> Option<Vec<u8>> { panic!("read without the override") };
    let (_, backend) = lab_config(plain, read, &info);
    assert_eq!(backend, None);
}

#[test]
fn a_refused_pair_is_counted_not_quoted() {
    let (recorded, info) = recording_log();
    let read = || Some(b"backend=metal".to_vec());
    let (_, backend) = lab_config(lab_app(), read, &info);
    assert_eq!(backend, None);
    assert_eq!(lines(&recorded), ["warning=RendererProp count=1"]);
}

#[test]
fn every_success_enters_the_apartment() {
    const S_OK: i32 = 0;
    const S_FALSE: i32 = 1;
    const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32.cast_signed();
    assert!(apartment_entered(S_OK));
    assert!(
        apartment_entered(S_FALSE),
        "the thread had one: it is ended once more"
    );
    assert!(!apartment_entered(RPC_E_CHANGED_MODE));
}

#[cfg(target_os = "windows")]
mod machine;
