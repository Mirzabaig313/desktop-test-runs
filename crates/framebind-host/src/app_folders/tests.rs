//! The paths of an app's folders on both desktop systems, and which folders an app reads.

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use framebind_core::{AppFolders, AppVersion, BuildCx, HostValues, app_folders, app_version};

use super::{NO_FOLDERS_LINE, local_folders, windows_folder, with_app_folders, xdg_folders};
use crate::AppConfig;
use crate::app_config::WindowIdentity;
use crate::driver::start_core;
use crate::host::Log;
use crate::test_support::fonts;
use crate::testing::{lines, recording_log};

const APP: &str = "dev.example.Notes";

/// An absolute path on every system the tests run on. Nothing is made there.
fn absolute(name: &str) -> PathBuf {
    std::env::temp_dir().join(name)
}

/// The XDG folders of [`APP`] with these variables set and no other.
fn xdg(set: &[(&str, PathBuf)]) -> Option<AppFolders> {
    xdg_folders(APP, |name| {
        let (_, value) = set.iter().find(|(set, _)| *set == name)?;
        Some(OsString::from(value))
    })
}

/// The app's files in the folder `data` of the user's programs.
fn data_files(data: &Path) -> PathBuf {
    data.join(APP).join("files")
}

#[test]
fn xdg_defaults_come_from_home() {
    let home = absolute("home");
    let folders = xdg(&[("HOME", home.clone())]).expect("a home");
    assert_eq!(folders.files(), data_files(&home.join(".local/share")));
    assert_eq!(folders.no_backup(), home.join(".local/state").join(APP));
    assert_eq!(folders.cache(), home.join(".cache").join(APP));
}

#[test]
fn each_variable_moves_its_folder() {
    let set = [
        ("XDG_DATA_HOME", absolute("data")),
        ("XDG_STATE_HOME", absolute("state")),
        ("XDG_CACHE_HOME", absolute("cache")),
    ];
    let folders = xdg(&set).expect("no home is needed");
    assert_eq!(folders.files(), data_files(&absolute("data")));
    assert_eq!(folders.no_backup(), absolute("state").join(APP));
    assert_eq!(folders.cache(), absolute("cache").join(APP));
}

#[test]
fn a_relative_variable_is_ignored() {
    let home = absolute("home");
    for relative in ["data", "./data", "../data", "~/data", ""] {
        let relative = PathBuf::from(relative);
        let set = [("HOME", home.clone()), ("XDG_DATA_HOME", relative.clone())];
        let folders = xdg(&set).expect("a home");
        assert_eq!(folders.files(), data_files(&home.join(".local/share")));
        assert_eq!(xdg(&[("HOME", relative)]), None, "nor is it a home");
    }
}

#[test]
fn no_home_gives_no_folders() {
    assert_eq!(xdg(&[]), None);
    let two = [
        ("XDG_DATA_HOME", absolute("data")),
        ("XDG_STATE_HOME", absolute("state")),
    ];
    assert_eq!(xdg(&two), None, "the cache needs a home");
}

#[test]
fn an_id_that_is_none_names_no_folder() {
    let home = |_: &str| Some(OsString::from(absolute("home")));
    for bad in [
        "",
        "notes",
        "..",
        "../../dev.example",
        "dev/example.app",
        "/dev.a",
    ] {
        assert_eq!(xdg_folders(bad, home), None);
        assert_eq!(local_folders(bad, &absolute("local")), None);
    }
}

#[test]
fn windows_folders_share_the_apps_one() {
    let local = absolute("local");
    let folders = local_folders(APP, &local).expect("an id and a path");
    let app = local.join("dev.example.notes");
    assert_eq!(folders.files(), app.join("files"));
    assert_eq!(folders.no_backup(), app.join("no_backup"));
    assert_eq!(folders.cache(), app.join("cache"));
    assert_eq!(
        local_folders(APP, Path::new("local")),
        None,
        "no whole path"
    );
}

#[test]
fn a_reserved_first_part_gets_a_prefix() {
    for (id, folder) in [
        ("com1.example.app", "_com1.example.app"),
        ("NUL.app", "_nul.app"),
        ("Lpt9.a", "_lpt9.a"),
        ("con.a.b", "_con.a.b"),
        ("com.example.nul", "com.example.nul"),
        ("com10.example", "com10.example"),
        ("console.app", "console.app"),
    ] {
        assert_eq!(windows_folder(id).as_deref(), Some(folder));
    }
}

fn some_folders(name: &str) -> AppFolders {
    let at = absolute(name);
    AppFolders::new(at.join("files"), at.join("cache"), at.join("no_backup")).expect("absolute")
}

/// What the root of `config`'s app reads while it is built, and the lines of the step.
fn read_by_the_root(
    adjust: impl FnOnce(AppConfig) -> AppConfig,
    find: impl FnOnce(&str) -> Option<AppFolders>,
) -> (Option<AppFolders>, Option<AppVersion>, Vec<String>) {
    let read = Rc::new(RefCell::new(None));
    let out = Rc::clone(&read);
    let config = AppConfig::new(move || {
        *out.borrow_mut() = Some((app_folders(), app_version()));
        |cx: &mut BuildCx| cx.element()
    });
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let config = with_app_folders(adjust(config), find, &log);
    drop(start_core(fonts(), &log, config).expect("the app builds"));
    let (folders, version) = read.borrow_mut().take().expect("the root ran");
    (folders, version, lines(&recorded))
}

fn named(config: AppConfig) -> AppConfig {
    config.with_window_identity(WindowIdentity::new("Notes", APP))
}

#[test]
fn the_root_build_reads_the_folders() {
    let version = AppVersion::new("1.0", 1).expect("short");
    let given = HostValues::new().with_app_version(version.clone());
    let (folders, kept, logged) = read_by_the_root(
        |config| named(config).with_host_values(given),
        |id| {
            assert_eq!(id, APP);
            Some(some_folders("found"))
        },
    );
    assert_eq!(folders, Some(some_folders("found")));
    assert_eq!(kept, Some(version), "the other values stay");
    assert!(logged.is_empty(), "{logged:?}");
}

#[test]
fn the_apps_own_folders_win() {
    let own = HostValues::new().with_folders(some_folders("own"));
    let (folders, _, logged) = read_by_the_root(
        |config| named(config).with_host_values(own),
        |_| panic!("the system is not asked"),
    );
    assert_eq!(folders, Some(some_folders("own")));
    assert!(logged.is_empty(), "{logged:?}");
}

#[test]
fn no_app_id_gives_no_folders() {
    let (folders, _, logged) = read_by_the_root(|config| config, |_| panic!("no id to look for"));
    assert_eq!(folders, None);
    assert_eq!(logged, [NO_FOLDERS_LINE]);
}

#[test]
fn folders_not_found_leave_one_fixed_line() {
    let (folders, _, logged) = read_by_the_root(named, |_| None);
    assert_eq!(folders, None);
    assert_eq!(logged, ["limit=folders"]);
}
