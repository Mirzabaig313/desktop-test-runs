//! The mapping on a real Windows. Every panic message holds numbers and fixed words only.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::super::view::{
    MappedFile, map_checked, only_administrators_change_folder, open_folder, rights_of,
};

const MAX: u64 = 64 << 20;

/// The fonts folder, as the machine names it.
fn fonts() -> PathBuf {
    let windows = std::env::var_os("SystemRoot").expect("Windows sets it");
    Path::new(&windows).join("Fonts")
}

/// A folder of this test's own, deleted on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let dir = format!("framebind-mapped-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(dir);
        std::fs::create_dir_all(&dir).expect("temp folder");
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs `icacls` on `path`, and says whether it went through.
fn icacls(path: &Path, rights: &[&str]) -> bool {
    Command::new("icacls")
        .arg(path)
        .args(rights)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[test]
fn a_font_of_windows_is_mapped() {
    let path = fonts().join("segoeui.ttf");
    let rights = rights_of(&std::fs::File::open(&path).expect("every Windows has Segoe UI"));
    let mapped = MappedFile::open_administrator_owned_in(&path, MAX, &[&fonts()]);
    let mapped = mapped.unwrap_or_else(|| panic!("not mapped: {rights:?}"));
    let read = std::fs::read(&path).expect("readable");
    assert_eq!(mapped.as_ref().len(), read.len());
    assert!(mapped.as_ref() == read, "the bytes differ");
}

#[test]
fn a_mapped_font_outlives_its_thread() {
    let path = fonts().join("segoeui.ttf");
    let opened = std::thread::spawn(move || {
        MappedFile::open_administrator_owned_in(&path, MAX, &[&fonts()])
    });
    let mapped = opened.join().expect("no panic").expect("mapped");
    assert_ne!(mapped.as_ref()[..4], [0; 4]);
}

#[test]
fn the_fonts_folder_passes_its_check() {
    let opened = open_folder(&fonts()).expect("every Windows has it");
    assert_eq!(rights_of(&opened), Ok(()));
    assert!(only_administrators_change_folder(&fonts()));
    let own = TempDir::new("folder");
    assert!(icacls(&own.0, &["/grant", "*S-1-1-0:(W)"]), "icacls");
    assert!(!only_administrators_change_folder(&own.0));
    assert!(!only_administrators_change_folder(&own.0.join("none")));
}

#[test]
fn a_file_others_can_write_is_refused() {
    let dir = TempDir::new("writable");
    let path = dir.0.join("font.ttf");
    std::fs::write(&path, b"font").expect("temp file");
    // Only administrators first: an elevated run could own such a file itself. A new file can hold
    // entries of its own beside those it inherits (its maker's, from the default access list),
    // which `/inheritance:r` keeps: `/reset` puts inherited ones in their place first.
    assert!(icacls(&path, &["/reset"]), "icacls, reset");
    let closed = [
        "/inheritance:r",
        "/grant",
        "*S-1-5-32-544:(F)",
        "*S-1-5-18:(F)",
        "*S-1-1-0:(R)",
    ];
    assert!(icacls(&path, &closed), "icacls, closed");
    assert!(
        icacls(&path, &["/setowner", "*S-1-5-32-544"]),
        "icacls, owner"
    );
    let resolved = std::fs::canonicalize(&path).expect("there");
    let rights = rights_of(&std::fs::File::open(&resolved).expect("readable"));
    assert!(map_checked(&resolved, MAX).is_some(), "closed: {rights:?}");
    // `S-1-1-0` is everyone.
    assert!(icacls(&path, &["/grant", "*S-1-1-0:(W)"]), "icacls, open");
    assert!(map_checked(&resolved, MAX).is_none(), "everyone writes it");
    let opened = MappedFile::open_administrator_owned_in(&path, MAX, &[&dir.0]);
    assert!(opened.is_none(), "below a named folder too");
}

#[test]
fn a_file_outside_the_folders_is_refused() {
    let path = fonts().join("segoeui.ttf");
    let outside = TempDir::new("outside");
    for (case, folders) in [("another", vec![outside.0.as_path()]), ("none", vec![])] {
        let opened = MappedFile::open_administrator_owned_in(&path, MAX, &folders);
        assert!(opened.is_none(), "{case}");
    }
    let out = fonts().join("..").join("win.ini");
    let opened = MappedFile::open_administrator_owned_in(&out, MAX, &[&fonts()]);
    assert!(opened.is_none(), "a path that leads out");
}

#[test]
fn a_size_past_the_bound_is_refused() {
    let path = fonts().join("segoeui.ttf");
    let len = std::fs::metadata(&path).expect("there").len();
    let open = |max| MappedFile::open_administrator_owned_in(&path, max, &[&fonts()]).is_some();
    assert_eq!((open(len), open(len - 1)), (true, false));
    assert!(map_checked(&fonts(), MAX).is_none(), "a folder");
}

#[test]
fn a_link_at_a_resolved_path_is_refused() {
    // A link put in the file's place after its path was resolved. Making one needs an elevated
    // run or the developer mode, which the test machine has.
    let dir = TempDir::new("link");
    let target = std::fs::canonicalize(fonts().join("segoeui.ttf")).expect("there");
    let link = dir.0.join("font.ttf");
    let made = std::os::windows::fs::symlink_file(&target, &link);
    if let Err(error) = made {
        panic!("no link: code {:?}", error.raw_os_error());
    }
    assert!(map_checked(&target, MAX).is_some(), "the file");
    assert!(map_checked(&link, MAX).is_none(), "a link to it");
}
