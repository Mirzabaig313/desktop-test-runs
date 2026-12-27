//! The search for the builder's folders in a program.

use std::path::Path;

use super::{Folder, folders, holds_any};
use crate::binary::MAX_PIECE_BYTES;
use crate::system::Os;
use crate::system::fake::FakeSystem;

fn list_on(os: Os, paths: &[&str]) -> Vec<Folder> {
    let folder = |path: &&str| Folder::new(os, Path::new(path)).expect("a folder");
    paths.iter().map(folder).collect()
}

fn list(paths: &[&str]) -> Vec<Folder> {
    list_on(Os::Linux, paths)
}

fn holds(bytes: &[u8], paths: &[&str]) -> bool {
    holds_any(bytes, &list(paths)).expect("read")
}

#[test]
fn a_path_across_two_pieces_is_found() {
    for (path, folder) in [("/home/dev/", "/home/dev"), ("/src/", "/src")] {
        // Every place around the end of the first and of the second piece.
        for end in [MAX_PIECE_BYTES, 2 * MAX_PIECE_BYTES] {
            for start in end - path.len() - 4..=end + 4 {
                let mut bytes = vec![b' '; 2 * MAX_PIECE_BYTES + 100];
                bytes[start..start + path.len()].copy_from_slice(path.as_bytes());
                assert!(holds(&bytes, &["/work/hello", folder]), "{path} {start}");
            }
        }
    }
}

#[test]
fn another_path_is_not_found() {
    let bytes = b"/home/developer/x /home/dev";
    assert!(!holds(bytes, &["/home/dev"]));
    assert!(!holds(b"", &["/home/dev"]));
    assert!(!holds(bytes, &[]));
}

/// The standard library's own paths, and those `trim-paths` writes, hold `/src/` too.
#[test]
fn a_short_folder_counts_only_as_a_paths_start() {
    let others = [
        "/rustc/0a1b2c/library/std/src/path.rs",
        "/cargo/registry/src/index.crates.io-1/ash-0.38.0/src/lib.rs",
        "./crates/hello/src/lib.rs",
        "../src/lib.rs",
        "framebind_core/src/lib.rs",
        "x-/src/lib.rs",
    ];
    for path in others {
        // Wherever the piece ends inside or before it.
        for before in [0, MAX_PIECE_BYTES - path.len(), MAX_PIECE_BYTES - 4] {
            for shift in 0..path.len() {
                let mut bytes = vec![0; before + shift];
                bytes.extend_from_slice(path.as_bytes());
                bytes.resize(bytes.len() + 100, 0);
                assert!(!holds(&bytes, &["/src"]), "{path} {before} {shift}");
            }
        }
    }
    for path in [
        "/src/app/main.rs",
        "\0/src/app/main.rs",
        "at /src/app/main.rs",
        "library/std/src/path.rs/src/app/main.rs",
    ] {
        assert!(holds(path.as_bytes(), &["/src"]), "{path}");
    }
}

/// `.rs` before a one-part folder is seen wherever the piece ends.
#[test]
fn a_path_behind_a_file_name_is_found_across_pieces() {
    let text = b"path.rs/src/app";
    for start in MAX_PIECE_BYTES - text.len() - 1..=MAX_PIECE_BYTES + 1 {
        let mut bytes = vec![0; start];
        bytes.extend_from_slice(text);
        assert!(holds(&bytes, &["/src"]), "{start}");
    }
}

#[test]
fn a_longer_folder_counts_behind_other_text() {
    for path in ["okname/home/dev/x.rs", "lib.rs/home/dev/x.rs"] {
        assert!(holds(path.as_bytes(), &["/home/dev"]), "{path}");
    }
}

#[test]
fn the_folders_are_home_cargos_and_the_apps() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.variable("HOME", "/home/dev/")
        .variable("CARGO_HOME", "/opt/cargo")
        .variable("RUSTUP_HOME", "/opt/rustup");
    let found = folders(&fake, &[Path::new("/work/hello")]);
    assert_eq!(
        found,
        list(&["/home/dev", "/opt/cargo", "/opt/rustup", "/work/hello"])
    );
    // The root folder is in every path, and a relative one names nothing.
    fake.variable("HOME", "/")
        .variable("CARGO_HOME", "cargo")
        .variable("RUSTUP_HOME", "");
    assert_eq!(
        folders(&fake, &[Path::new("/work/hello")]),
        list(&["/work/hello"])
    );
    assert!(
        !holds(b"/home/developer", &["/home/dev"]),
        "the / behind it"
    );
}

/// Rust writes a Windows path with either separator, and Windows compares names without case.
#[test]
fn a_windows_folder_is_found_in_every_form() {
    let folders = list_on(Os::Windows, &[r"C:\Users\dev", r"D:\src\"]);
    for (text, wanted) in [
        (r"C:\Users\dev\.cargo\registry\src\x.rs", true),
        (r"c:\users\DEV\x.rs", true),
        ("C:/Users/dev/x.rs", true),
        (r"\\?\C:\Users\dev\x.rs", true),
        (r"lib.rsC:\Users\dev\x.rs", true),
        (r"D:\src\main.rs", true),
        (r"C:\Users\developer\x.rs", false),
        (r"/rustc/0a1b\library\std\src\path.rs", false),
        (r".\crates\hello\src\lib.rs", false),
    ] {
        let found = holds_any(text.as_bytes(), &folders).expect("read");
        assert_eq!(found, wanted, "{text}");
    }
    // A drive's root is in every path.
    for root in [r"C:\", "C:/", "C:"] {
        assert_eq!(Folder::new(Os::Windows, Path::new(root)), None, "{root}");
    }
}

/// `cd` in PowerShell can give a tool its folder in the long form.
#[test]
fn a_long_windows_path_is_found_in_the_plain_form() {
    let long = [r"\\?\C:\work\hello", r"\\?\UNC\server\share\hello"];
    let plain = [r"C:\work\hello", r"\\server\share\hello"];
    assert_eq!(list_on(Os::Windows, &long), list_on(Os::Windows, &plain));
    assert_eq!(Folder::new(Os::Windows, Path::new(r"\\?\C:\")), None);
}

#[test]
fn a_windows_folder_across_two_pieces_is_found() {
    let folders = list_on(Os::Windows, &[r"C:\Users\dev"]);
    let path = br"C:\Users\dev\";
    for start in MAX_PIECE_BYTES - path.len() - 1..=MAX_PIECE_BYTES + 1 {
        let mut bytes = vec![b' '; MAX_PIECE_BYTES + 100];
        bytes[start..start + path.len()].copy_from_slice(path);
        assert!(holds_any(&bytes[..], &folders).expect("read"), "{start}");
    }
}

/// Cargo on Windows keeps its folder below `USERPROFILE`, also when a shell sets `HOME`.
#[test]
fn the_windows_folders_are_both_homes() {
    let mut fake = FakeSystem::new(Os::Windows);
    fake.variable("USERPROFILE", r"C:\Users\dev")
        .variable("HOME", r"D:\home")
        .variable("CARGO_HOME", r"E:\cargo");
    let found = folders(&fake, &[Path::new(r"C:\work\hello")]);
    let wanted = [r"D:\home", r"C:\Users\dev", r"E:\cargo", r"C:\work\hello"];
    assert_eq!(found, list_on(Os::Windows, &wanted));
}

/// A tool may write the folder a link leads to, and a file URL writes a space as `%20`.
#[test]
fn a_linked_folder_and_a_space_count_in_both_forms() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.variable("HOME", "/home/dev")
        .link(Path::new("/home/dev"), Path::new("/Volumes/Big Disk/dev"))
        .folder(Path::new("/Volumes/Big Disk/dev"));
    assert_eq!(
        folders(&fake, &[Path::new("/work/hello"), Path::new("/home/dev")]),
        list(&[
            "/home/dev",
            "/Volumes/Big Disk/dev",
            "/Volumes/Big%20Disk/dev",
            "/work/hello",
        ])
    );
}
