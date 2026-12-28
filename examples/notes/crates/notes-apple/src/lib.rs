//! The app as a static library, which the Swift code in `apple/` links.
//!
//! `app!` names the root view. It also zeroes memory that the app frees, so no secret stays there.

use std::path::PathBuf;

use framebind_apple::AppConfig;
use framebind_plugin_secure_store_apple::SecureStoreHalf;

/// The app's folder in Application Support, made at the first start. Apple's host names no folder
/// for an app. On an iPhone the home folder is the app's own container.
fn own_folder() -> Option<PathBuf> {
    let folder = std::env::home_dir()?.join("Library/Application Support/dev.framebind.notes");
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

framebind_apple::app!(|| {
    AppConfig::new(|| notes::app_in(own_folder())).platform_half(SecureStoreHalf::new())
});
