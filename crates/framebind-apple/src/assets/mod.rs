//! Apple's asset reader: the app bundle's `assets/` folder, behind core's [`AssetReader`] port.
//!
//! `scripts/build-apple.sh` copies an app's assets folder into the bundle as `assets/`, inside
//! its resources folder: `Contents/Resources/assets/` in a Mac or Catalyst app, `assets/` at the
//! root of an iPhone or simulator app. The reader finds that folder once, from the main bundle
//! (`CFBundleGetMainBundle`, `CFBundleCopyResourcesDirectoryURL`,
//! `CFURLGetFileSystemRepresentation`), with its links resolved; a bundle without one has no
//! assets, and every read is not found.
//!
//! A read joins the asset's path to the folder and refuses it unless the path lies below the
//! folder as written and again with its links resolved (the rule the font entries follow), so
//! neither `..` nor a link leads out. The file is then read by `framebind-host`'s [`HostFiles`]:
//! an open that never waits, a regular file only, its length checked against the cap before a
//! byte is read, the bytes into one wiping buffer. The paths it builds are wiped when dropped.
//!
//! A path is checked and then opened, so a process that can write the bundle could swap a file
//! between the two; an iPhone app's bundle is read-only, and a Mac user who can write the bundle
//! can already change the app itself.

use std::ffi::OsStr;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use framebind_core::image::FileReader;
use framebind_core::image::{AssetPath, AssetReader, FilePath, ImageError, Zeroizing};
use framebind_core::plugin::CancelToken;
use framebind_host::files::HostFiles;
use framebind_host::mapped_file::under_folders;

use crate::image_decoder::Owned;
use crate::image_decoder::bindings;

#[cfg(test)]
mod tests;

/// The longest resources folder path read from the bundle, in bytes, with its NUL: macOS's and
/// iOS's `PATH_MAX` (`sys/syslimits.h`).
const MAX_BUNDLE_PATH_BYTES: usize = 1_024;

/// The reader `AppleHost` installs.
pub(crate) struct AppleAssets {
    /// The assets folder with its links resolved, or `None` when the bundle has none.
    root: Option<String>,
    files: HostFiles,
}

impl AppleAssets {
    /// The reader of the main bundle's `assets/` folder.
    pub(crate) fn from_main_bundle() -> AppleAssets {
        match resources_folder() {
            Some(resources) => AppleAssets::in_folder(&resources.join("assets")),
            None => AppleAssets {
                root: None,
                files: HostFiles::new(),
            },
        }
    }

    /// The reader of `folder`, resolved now; none when it does not exist, is not UTF-8 or is `/`.
    /// A `folder` that is a file is kept: every read below it fails as not found
    /// ([`read_in`]). No `stat` asks what it is, since an iPhone app that calls `stat` must
    /// state a required reason for it (`PrivacyInfo.xcprivacy`).
    pub(crate) fn in_folder(folder: &Path) -> AppleAssets {
        let root = std::fs::canonicalize(folder)
            .ok()
            .and_then(|real| real.into_os_string().into_string().ok())
            .filter(|real| real != "/");
        AppleAssets {
            root,
            files: HostFiles::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn root(&self) -> Option<&str> {
        self.root.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn files(&self) -> &HostFiles {
        &self.files
    }
}

impl AssetReader for AppleAssets {
    fn read(
        &self,
        path: &AssetPath,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        let root = self.root.as_deref().ok_or(ImageError::NotFound)?;
        read_in(&self.files, root, path.as_str(), max_bytes, cancel)
    }
}

/// The asset at `path` below `root` (resolved, absolute), at most `max_bytes` of it.
///
/// # Errors
///
/// [`ImageError::Malformed`] for a path that is empty, absolute, or holds an empty, `.` or `..`
/// part, or that does not lie below `root` as written; [`ImageError::NotFound`] when no file is
/// there, or when `root` or a folder of the path is a file; [`ImageError::Io`] when its links lead
/// out of `root`, or as [`HostFiles`] answers;
/// [`ImageError::TooLarge`] past `max_bytes`; [`ImageError::Cancelled`].
pub(crate) fn read_in(
    files: &HostFiles,
    root: &str,
    path: &str,
    max_bytes: usize,
    cancel: &CancelToken,
) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    if cancel.is_cancelled() {
        return Err(ImageError::Cancelled);
    }
    let plain = |part: &str| !part.is_empty() && part != "." && part != "..";
    if path.contains('\0') || !path.split('/').all(plain) {
        return Err(ImageError::Malformed);
    }
    // Made at its whole length at once, so no regrowth leaves an unwiped copy of the path.
    let mut joined = Zeroizing::new(Vec::with_capacity(root.len() + 1 + path.len()));
    joined.extend_from_slice(root.as_bytes());
    joined.push(b'/');
    joined.extend_from_slice(path.as_bytes());
    let joined_path = Path::new(OsStr::from_bytes(&joined));
    // The path as written: no link is followed yet.
    if !under_folders(joined_path, &[root]) {
        return Err(ImageError::Malformed);
    }
    let resolved = std::fs::canonicalize(joined_path).map_err(|error| match error.kind() {
        // `ENOTDIR`: `root` or a folder of the path is a file, so no asset is there.
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => ImageError::NotFound,
        _ => ImageError::Io,
    })?;
    let resolved = Zeroizing::new(resolved.into_os_string().into_vec());
    // The path with its links resolved: a link out of the folder is refused here.
    if !under_folders(Path::new(OsStr::from_bytes(&resolved)), &[root]) {
        return Err(ImageError::Io);
    }
    let resolved = std::str::from_utf8(&resolved).map_err(|_| ImageError::Io)?;
    let file = FilePath::new(resolved).map_err(|_| ImageError::Io)?;
    files.read(&file, max_bytes, cancel)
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
