//! The app's folders on a real file system, below a temporary home.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;

use framebind_core::AppFolders;

use super::{make_own, own_folders, own_folders_of};
use crate::test_support::Home;

const APP: &str = "dev.example.Notes";

fn own(home: &Home) -> Option<AppFolders> {
    own_folders(APP, home.variable())
}

fn mode(folder: &Path) -> u32 {
    let found = fs::symlink_metadata(folder).expect("it is there");
    found.permissions().mode() & 0o777
}

/// The folders with each variable at a place below `home`, a relative one, and no `HOME`.
fn placed(home: &Home, data: &str, state: &str, cache: &str) -> Option<AppFolders> {
    own_folders(APP, |name| {
        let place = match name {
            "XDG_DATA_HOME" => data,
            "XDG_STATE_HOME" => state,
            "XDG_CACHE_HOME" => cache,
            _ => return None,
        };
        // Joined as text: a `Path` would drop a slash at the end from the comparison.
        let mut place_text = home.path().as_os_str().to_owned();
        place_text.push("/");
        place_text.push(place);
        Some(place_text)
    })
}

#[test]
fn folders_in_one_place_are_refused() {
    let home = Home::new();
    for (data, state, cache) in [
        ("a", "b", "a"),
        ("a", "a", "b"),
        ("b", "a", "a"),
        ("a", "a", "a"),
        ("a", "b", "a/"),
        ("b", "a", "a//"),
        ("a", "b", "c/../a"),
        ("b", "c/../a", "./a"),
    ] {
        let found = placed(&home, data, state, cache);
        assert_eq!(found, None, "{data}, {state}, {cache}");
    }
    assert!(placed(&home, "a", "b", "c").is_some(), "three places");
}

#[test]
fn a_folder_inside_another_is_refused() {
    let home = Home::new();
    let below_files = format!("a/{APP}/files/deep");
    let below_state = format!("b/{APP}");
    for (data, state, cache) in [
        ("a", "b", below_files.as_str()),
        ("a", below_files.as_str(), "c"),
        ("a", "b", below_state.as_str()),
        (below_state.as_str(), "b", "c"),
    ] {
        let found = placed(&home, data, state, cache);
        assert_eq!(found, None, "{data}, {state}, {cache}");
    }
}

#[test]
fn a_link_to_another_place_is_refused() {
    let home = Home::new();
    fs::create_dir(home.path().join("a")).expect("made");
    symlink(home.path().join("a"), home.path().join("link")).expect("linked");
    assert_eq!(placed(&home, "a", "b", "link"), None);
    assert_eq!(placed(&home, "link", "a", "c"), None);
    assert!(placed(&home, "link", "b", "c").is_some());
}

#[test]
fn names_that_begin_alike_are_apart() {
    let home = Home::new();
    let beside = format!("a/{APP}-cache");
    assert!(placed(&home, "a", "b", &beside).is_some());
}

#[test]
fn a_folder_everyone_can_write_is_refused() {
    let home = Home::new();
    let folders = own(&home).expect("made");
    let app = folders.files().parent().expect("the app's one").to_owned();
    for folder in [&app, folders.files(), folders.no_backup(), folders.cache()] {
        let set = |mode| fs::set_permissions(folder, fs::Permissions::from_mode(mode));
        set(0o777).expect("ours");
        assert_eq!(own(&home), None, "everyone can write");
        set(0o1777).expect("ours");
        assert_eq!(own(&home), None, "nor with the sticky bit");
        set(0o775).expect("ours");
        assert!(own(&home).is_some(), "the group may");
    }
}

#[test]
fn root_makes_nothing_in_a_users_home() {
    let home = Home::new();
    // Run by a user the home is not root's already; run by root this makes it so.
    let _ = std::os::unix::fs::chown(home.path(), Some(1), None);
    assert_eq!(own_folders_of(APP, home.variable(), 0), None);
    let made = fs::read_dir(home.path()).expect("a folder").count();
    assert_eq!(made, 0);
}

#[test]
fn a_linked_app_folder_in_the_data_is_refused() {
    let home = Home::new();
    let elsewhere = Home::new();
    fs::create_dir_all(home.path().join(".local/share")).expect("made");
    symlink(elsewhere.path(), home.path().join(".local/share").join(APP)).expect("linked");
    assert_eq!(own(&home), None);
    let left = fs::read_dir(elsewhere.path()).expect("a folder").count();
    assert_eq!(left, 0, "nothing was made behind the link");
}

/// An app that erases its files keeps the pictures a package put beside them.
#[test]
fn the_files_lie_beside_the_assets() {
    let home = Home::new();
    let app = home.path().join(".local/share").join(APP);
    fs::create_dir_all(app.join("assets")).expect("a package's");
    let folders = own(&home).expect("made");
    assert_eq!(folders.files(), app.join("files"));
    fs::remove_dir_all(folders.files()).expect("erased");
    assert!(app.join("assets").is_dir());
}

#[test]
fn new_folders_are_for_the_owner_only() {
    let home = Home::new();
    let folders = own(&home).expect("made");
    for folder in [folders.files(), folders.no_backup(), folders.cache()] {
        assert!(folder.starts_with(home.path()));
        assert_eq!(mode(folder), 0o700);
        let above = folder.parent().expect("it lies in a folder");
        assert_eq!(mode(above), 0o700, "made on the way");
    }
    assert_eq!(own(&home), Some(folders), "the next start has them too");
}

#[test]
fn a_folder_that_is_there_keeps_its_mode() {
    let home = Home::new();
    let share = home.path().join(".local/share");
    fs::create_dir_all(&share).expect("made");
    fs::set_permissions(&share, fs::Permissions::from_mode(0o755)).expect("ours");
    let folders = own(&home).expect("made");
    assert_eq!(mode(&share), 0o755);
    assert_eq!(mode(folders.files()), 0o700);
}

#[test]
fn a_linked_folder_is_refused() {
    let home = Home::new();
    let elsewhere = Home::new();
    fs::create_dir_all(home.path().join(".local/state")).expect("made");
    symlink(elsewhere.path(), home.path().join(".local/state").join(APP)).expect("linked");
    assert_eq!(own(&home), None);
    let left = fs::read_dir(elsewhere.path()).expect("a folder").count();
    assert_eq!(left, 0, "nothing was made behind the link");
}

#[test]
fn a_link_above_the_folder_is_followed() {
    let home = Home::new();
    let disk = Home::new();
    fs::create_dir(home.path().join(".local")).expect("made");
    symlink(disk.path(), home.path().join(".local/share")).expect("linked");
    assert!(own(&home).is_some());
    assert!(disk.path().join(APP).is_dir());
}

#[test]
fn a_file_in_the_place_is_refused() {
    let home = Home::new();
    fs::create_dir(home.path().join(".cache")).expect("made");
    fs::write(home.path().join(".cache").join(APP), b"").expect("written");
    assert_eq!(own(&home), None);
}

#[test]
fn a_folder_of_another_user_is_refused() {
    let home = Home::new();
    let owner = fs::metadata(home.path()).expect("it is there").uid();
    let folder = home.path().join(APP);
    assert!(make_own(&folder, owner));
    assert!(!make_own(&folder, owner.wrapping_add(1)));
}

#[test]
fn a_home_that_is_closed_gives_no_folders() {
    // `/proc` takes no new folder, from root neither.
    let closed = |name: &str| (name == "HOME").then(|| OsString::from("/proc/framebind"));
    assert_eq!(own_folders(APP, closed), None);
}
