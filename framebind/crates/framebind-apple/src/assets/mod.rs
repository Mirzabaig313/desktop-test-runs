//! Apple's asset reader: the app bundle's `assets/` folder, behind core's [`AssetReader`] port.
//!
//! `scripts/build-apple.sh` copies an app's assets folder into the bundle as `assets/`, inside
//! its resources folder: `Contents/Resources/assets/` in a Mac or Catalyst app, `assets/` at the
//! root of an iPhone or simulator app. The reader finds that folder once, from the main bundle
//! (`CFBundleGetMainBundle`, `CFBundleCopyResourcesDirectoryURL`,
//! `CFURLGetFileSystemRepresentation`), with its links resolved; a bundle without one has no
//! assets, and every read is not found.
//!
//! A read is `framebind-host`'s [`FolderAssets`]: it joins the asset's path to the folder and
//! refuses it unless the path lies below the folder as written and again with its links resolved
//! (the rule the font entries follow), so neither `..` nor a link leads out. The file is then read
//! by `HostFiles`: an open that never waits, a regular file only, its length checked against the
//! cap before a byte is read, the bytes into one wiping buffer. The paths it builds are wiped
//! when dropped.
//!
//! A path is checked and then opened, so a process that can write the bundle could swap a file
//! between the two; an iPhone app's bundle is read-only, and a Mac user who can write the bundle
//! can already change the app itself.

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

/// The longest resources folder path read from the bundle, in bytes, with its NUL: macOS's and
/// iOS's `PATH_MAX` (`sys/syslimits.h`).
const MAX_BUNDLE_PATH_BYTES: usize = 1_024;

/// The reader `AppleHost` installs.
pub(crate) struct AppleAssets(FolderAssets);

impl AppleAssets {
    /// The reader of the main bundle's `assets/` folder; a bundle without one has no assets.
    pub(crate) fn from_main_bundle() -> AppleAssets {
        match resources_folder() {
            Some(resources) => AppleAssets::in_folder(&resources.join("assets")),
            None => AppleAssets(FolderAssets::default()),
        }
    }

    /// The reader of `folder`, as [`FolderAssets::in_folder`] resolves it.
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

/// The main bundle's resources folder, or `None` when Core Foundation answers none.
pub(crate) fn resources_folder() -> Option<PathBuf> {
    // SAFETY: takes nothing; answers the process's main bundle, not retained for the caller, or
    // NULL.
    let bundle = unsafe { bindings::CFBundleGetMainBundle() };
    if bundle.is_null() {
        return None;
    }
    // SAFETY: a live bundle (the main bundle lives as long as the process).
    let url = unsafe { bindings::CFBundleCopyResourcesDirectoryURL(bundle) };
    // SAFETY: a `Copy` call, so this call owns the URL; released with `CFRelease`.
    let url = unsafe { Owned::new(url, bindings::CFRelease) }?;
    let mut buffer = [0u8; MAX_BUNDLE_PATH_BYTES];
    // SAFETY: a live URL, and `buffer` is `MAX_BUNDLE_PATH_BYTES` writable bytes, the length
    // passed; the call writes a NUL-terminated path within it or answers false.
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
