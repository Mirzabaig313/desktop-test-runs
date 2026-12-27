//! The asset reader over a temporary folder standing in for an app's assets folder.

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;

use super::*;
use crate::files::tests::{Scratch, long_folders};

/// `root/assets/` with `images/photo.png` (100 bytes), and `root/outside.png` beside the assets
/// folder.
pub(super) fn bundle() -> (Scratch, FolderAssets) {
    let dir = Scratch::new("assets");
    let assets = dir.0.join("assets");
    fs::create_dir_all(assets.join("images")).expect("folders");
    fs::write(assets.join("images/photo.png"), [7u8; 100]).expect("asset");
    fs::write(dir.0.join("outside.png"), [9u8; 10]).expect("outside file");
    let reader = FolderAssets::in_folder(&assets);
    assert!(reader.has_folder());
    (dir, reader)
}

/// A read that skips the check of `AssetPath`, so that the reader's own checks are seen.
pub(super) fn read(
    reader: &FolderAssets,
    path: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, ImageError> {
    let root = reader.root.as_deref().expect("a folder");
    let cancel = CancelToken::new();
    read_in(&reader.files, root, path, max_bytes, &cancel).map(|bytes| bytes.to_vec())
}

#[test]
fn a_path_that_climbs_out_is_refused() {
    let (_dir, reader) = bundle();
    for path in [
        "../outside.png",
        "images/../../outside.png",
        "/etc/hosts",
        "",
        "images/./photo.png",
    ] {
        assert_eq!(
            read(&reader, path, 1_000),
            Err(ImageError::Malformed),
            "{path}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_folder_is_refused() {
    let (dir, reader) = bundle();
    let assets = dir.0.join("assets");
    symlink(dir.0.join("outside.png"), assets.join("link.png")).expect("link");
    symlink(&dir.0, assets.join("up")).expect("folder link");
    assert_eq!(read(&reader, "link.png", 1_000), Err(ImageError::Io));
    assert_eq!(read(&reader, "up/outside.png", 1_000), Err(ImageError::Io));
    // A link that stays inside the folder is read.
    symlink(assets.join("images/photo.png"), assets.join("inside.png")).expect("link");
    assert_eq!(read(&reader, "inside.png", 1_000).map(|b| b.len()), Ok(100));
}

#[test]
fn a_length_past_the_cap_is_refused_before_reading() {
    let (_dir, reader) = bundle();
    assert_eq!(
        read(&reader, "images/photo.png", 99),
        Err(ImageError::TooLarge)
    );
    assert_eq!(
        read(&reader, "images/photo.png", 100).map(|b| b.len()),
        Ok(100)
    );
}

#[test]
fn a_missing_asset_is_not_found() {
    let (_dir, reader) = bundle();
    assert_eq!(
        read(&reader, "images/none.png", 1_000),
        Err(ImageError::NotFound)
    );
}

/// One file with a name outside the folder and two inside: each inside name is its own.
#[test]
fn an_asset_with_other_names_is_read() {
    let (dir, reader) = bundle();
    let assets = dir.path("assets");
    for name in ["images/second.png", "third.png"] {
        fs::hard_link(dir.path("outside.png"), assets.join(name)).expect("a hard link");
    }
    for name in ["images/second.png", "third.png"] {
        assert_eq!(read(&reader, name, 1_000), Ok(vec![9; 10]), "{name}");
    }
}

#[test]
fn an_asset_with_a_long_path_is_read() {
    let (dir, reader) = bundle();
    let folders = long_folders();
    let folder = dir.path("assets").join(&folders);
    fs::create_dir_all(&folder).expect("folders");
    fs::write(folder.join("photo.png"), [5u8; 20]).expect("asset");
    let path = format!("{folders}/photo.png");
    assert_eq!(read(&reader, &path, 1_000), Ok(vec![5; 20]));
}

/// `images` is a folder, and `photo.png` one that is not there.
#[test]
fn a_folder_is_not_a_file() {
    let (_dir, reader) = bundle();
    assert_eq!(read(&reader, "images", 1_000), Err(ImageError::Io));
    let below_a_file = read(&reader, "images/photo.png/x.png", 1_000);
    assert_eq!(below_a_file, Err(ImageError::NotFound));
}

fn asset(path: &str) -> AssetPath {
    AssetPath::new(path).expect("a relative path")
}

#[test]
fn an_asset_is_read_through_the_port() {
    let (_dir, reader) = bundle();
    let bytes = reader.read(&asset("images/photo.png"), 100, &CancelToken::new());
    assert_eq!(bytes.expect("reads").as_slice(), &[7u8; 100]);
}

#[test]
fn a_missing_folder_has_no_assets() {
    let (dir, _) = bundle();
    let missing = FolderAssets::in_folder(&dir.path("none"));
    assert!(!missing.has_folder());
    for reader in [missing, FolderAssets::default()] {
        let answer = reader.read(&asset("images/photo.png"), 1_000, &CancelToken::new());
        assert_eq!(answer, Err(ImageError::NotFound));
    }
}

/// A file where the folder belongs, and the root of the file system, hold no assets.
#[test]
fn a_root_that_is_no_folder_has_none() {
    let (dir, _) = bundle();
    let root = dir.0.ancestors().last().expect("the root");
    assert!(!FolderAssets::in_folder(root).has_folder());
    let file = FolderAssets::in_folder(&dir.path("outside.png"));
    let answer = file.read(&asset("images/photo.png"), 1_000, &CancelToken::new());
    assert_eq!(answer, Err(ImageError::NotFound));
}

#[test]
fn a_cancelled_read_is_refused() {
    let (_dir, reader) = bundle();
    let cancel = CancelToken::new();
    cancel.cancel();
    // Also for one that is not there: a cancelled read looks for nothing.
    for path in ["images/photo.png", "images/none.png"] {
        let answer = reader.read(&asset(path), 1_000, &cancel);
        assert_eq!(answer, Err(ImageError::Cancelled), "{path}");
    }
}
