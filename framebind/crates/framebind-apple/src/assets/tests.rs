//! The bundle's asset reader over a temporary folder standing in for the bundle's `assets/`.

use std::fs;

use framebind_core::image::{AssetPath, AssetReader, ImageError};
use framebind_core::plugin::CancelToken;

use super::AppleAssets;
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
fn a_missing_asset_is_not_found() {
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
