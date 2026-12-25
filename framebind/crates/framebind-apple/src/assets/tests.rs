//! The bundle's asset reader over a temporary folder standing in for the bundle's `assets/`.

use std::fs;
use std::os::unix::fs::symlink;

use framebind_core::image::{AssetPath, AssetReader, ImageError};
use framebind_core::plugin::CancelToken;

use super::{AppleAssets, read_in};
use crate::test_support::TempDir;

/// A bundle stand-in: `root/assets/` with `images/photo.png` (100 bytes), and `root/outside.png`
/// beside the assets folder.
fn bundle() -> (TempDir, AppleAssets) {
    let dir = TempDir::new();
    let assets = dir.0.join("assets");
    fs::create_dir_all(assets.join("images")).expect("folders");
    fs::write(assets.join("images/photo.png"), [7u8; 100]).expect("asset");
    fs::write(dir.0.join("outside.png"), [9u8; 10]).expect("outside file");
    let reader = AppleAssets::in_folder(&assets);
    (dir, reader)
}

fn read(reader: &AppleAssets, path: &str, max_bytes: usize) -> Result<Vec<u8>, ImageError> {
    let cancel = CancelToken::new();
    match reader.root() {
        Some(root) => read_in(reader.files(), root, path, max_bytes, &cancel),
        None => Err(ImageError::NotFound),
    }
    .map(|bytes| bytes.to_vec())
}

#[test]
fn a_bundle_asset_is_read() {
    let (_dir, reader) = bundle();
    let path = AssetPath::new("images/photo.png").expect("a path");
    let bytes = reader
        .read(&path, 1_000, &CancelToken::new())
        .expect("reads");
    assert_eq!(bytes.as_slice(), &[7u8; 100]);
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
    let missing = AppleAssets::in_folder(std::path::Path::new("/no/such/framebind/folder"));
    let path = AssetPath::new("images/photo.png").expect("a path");
    assert_eq!(
        missing.read(&path, 1_000, &CancelToken::new()).err(),
        Some(ImageError::NotFound)
    );
}

#[test]
fn a_root_that_is_not_a_folder_has_no_assets() {
    // A file where the assets folder belongs: every read is not found, as with no folder.
    let (dir, _) = bundle();
    let reader = AppleAssets::in_folder(&dir.0.join("outside.png"));
    let path = AssetPath::new("images/photo.png").expect("a path");
    assert_eq!(
        reader.read(&path, 1_000, &CancelToken::new()).err(),
        Some(ImageError::NotFound)
    );
}

#[test]
fn a_cancelled_read_is_refused() {
    let (_dir, reader) = bundle();
    let cancel = CancelToken::new();
    cancel.cancel();
    let path = AssetPath::new("images/photo.png").expect("a path");
    assert_eq!(
        reader.read(&path, 1_000, &cancel).err(),
        Some(ImageError::Cancelled)
    );
}

#[test]
fn the_main_bundle_has_a_resources_folder() {
    // A test binary is not in an app bundle; Core Foundation answers its folder, and the reader
    // finds no `assets/` there, so every read is not found.
    let reader = AppleAssets::from_main_bundle();
    let path = AssetPath::new("images/photo.png").expect("a path");
    assert_eq!(
        reader.read(&path, 1_000, &CancelToken::new()).err(),
        Some(ImageError::NotFound)
    );
    assert!(
        super::resources_folder().is_some(),
        "the main bundle answers a folder"
    );
}
