//! Reads an app's assets from the `assets/` folder in its bundle's resources folder, over
//! [`FolderAssets`], which refuses a path that leads out of the folder. A bundle without the folder
//! has no assets.
//!
//! A path is checked and then opened. A program that can write the bundle could swap a file between
//! the two, but it could change the app itself as well.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use framebind_core::image::{AssetPath, AssetReader, ImageError, Zeroizing};
use framebind_core::plugin::CancelToken;
use framebind_host::assets::FolderAssets;

use crate::image_decoder::Owned;
use crate::image_decoder::bindings;

#[cfg(test)]
mod tests;

/// `PATH_MAX` of `sys/syslimits.h`, which counts the NUL.
const MAX_BUNDLE_PATH_BYTES: usize = 1_024;

pub(crate) struct AppleAssets(FolderAssets);

impl AppleAssets {
    pub(crate) fn from_main_bundle() -> AppleAssets {
        match resources_folder() {
            Some(resources) => AppleAssets::in_folder(&resources.join("assets")),
            None => AppleAssets(FolderAssets::default()),
        }
    }

    pub(crate) fn in_folder(folder: &Path) -> AppleAssets {
        AppleAssets(FolderAssets::in_folder(folder))
    }
}

impl AssetReader for AppleAssets {
    fn read(
        &self,
        path: &AssetPath,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        self.0.read(path, max_bytes, cancel)
    }
}

/// `None` when Core Foundation answers none.
pub(crate) fn resources_folder() -> Option<PathBuf> {
    // SAFETY: takes nothing. The answer is NULL or the main bundle, not retained.
    let bundle = unsafe { bindings::CFBundleGetMainBundle() };
    if bundle.is_null() {
        return None;
    }
    // SAFETY: the main bundle lives as long as the process.
    let url = unsafe { bindings::CFBundleCopyResourcesDirectoryURL(bundle) };
    // SAFETY: a `Copy` call, so the URL is owned here and released with `CFRelease`.
    let url = unsafe { Owned::new(url, bindings::CFRelease) }?;
    let mut buffer = [0u8; MAX_BUNDLE_PATH_BYTES];
    // SAFETY: a live URL, and `buffer` has the length passed. The call writes a NUL-terminated path
    // within it or answers false.
    let written = unsafe {
        bindings::CFURLGetFileSystemRepresentation(
            url.as_ptr(),
            1,
            buffer.as_mut_ptr(),
            MAX_BUNDLE_PATH_BYTES as isize,
        )
    };
    if written == 0 {
        return None;
    }
    let end = buffer.iter().position(|&byte| byte == 0)?;
    Some(PathBuf::from(OsStr::from_bytes(&buffer[..end])))
}
