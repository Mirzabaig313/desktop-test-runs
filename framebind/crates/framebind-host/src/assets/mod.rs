//! An app's own pictures: the folder that holds them on Linux and Windows (`places`), and the
//! reader of one below its folder ([`FolderAssets`]), which Apple's host uses too.
//!
//! A path below the folder is hostile input. It is refused unless it lies below the folder as
//! written and again with its links resolved, so neither `..` nor a link leads out; the file is
//! then read by [`HostFiles`]: a regular file only, its size checked against the cap before a byte
//! is read, the bytes into one wiping buffer. The paths built here are wiped when dropped.
//!
//! Windows adds three rules, so that an asset that loads there loads on every system:
//! - a `\` in the path is refused;
//! - a name that Windows would read as another one (a dot or a space at its end, a device's name,
//!   a character no file name holds) is not found;
//! - a name in another case than the file's is not found.
//!
//! There a link or a junction on the way is refused too, wherever it leads, before anything
//! follows it: one that points to a share would make Windows sign in to that machine. A program's
//! assets folder that is a link itself counts as none.
//!
//! A path is checked and then opened, so someone who can write the folder could swap a file
//! between the two; they can put another picture in its place too, and nearly always the program
//! beside it. On Windows a part swapped for a link to a share in that gap is followed, and Windows
//! signs in to that machine. An asset meets the limits of a picture from the network.

use std::path::Path;

use framebind_core::image::{AssetPath, AssetReader, ImageError};
use framebind_core::plugin::CancelToken;
use zeroize::Zeroizing;

use crate::files::HostFiles;

mod places;
#[cfg(unix)]
mod unix;
#[cfg(any(windows, test))]
mod windows;

#[cfg(unix)]
use self::unix as system;
#[cfg(windows)]
use self::windows as system;

/// Reads assets below one folder. With no folder every read is [`ImageError::NotFound`].
#[derive(Default)]
pub struct FolderAssets {
    /// The folder, absolute, with its links resolved; `None` when there is none.
    root: Option<String>,
    files: HostFiles,
}

impl FolderAssets {
    /// The reader of the running program's assets, for the app whose id is `app_id`: the folder
    /// `assets` beside the program; on Linux, for a program in a folder named `bin`, the folder
    /// `../share/<app_id>/assets` from there. That one folder is looked for once, here, from the
    /// program's own path with its links resolved: no variable and no working folder moves it.
    /// On Windows a folder that is a link or a junction itself is not followed, and is none.
    pub fn of_program(app_id: &str) -> FolderAssets {
        places::program_assets(app_id)
            .map(|folder| FolderAssets::in_program_folder(&folder))
            .unwrap_or_default()
    }

    /// The reader of `folder`, the assets folder of a program, unless the system's half may not
    /// follow it.
    fn in_program_folder(folder: &Path) -> FolderAssets {
        if system::may_follow(folder) {
            FolderAssets::in_folder(folder)
        } else {
            FolderAssets::default()
        }
    }

    /// The reader of `folder`, resolved now; one with no folder when `folder` does not exist, is
    /// not UTF-8 or is the root of a file system. A `folder` that is a file is kept, and every
    /// read below it is not found: nothing asks what it is, since an iPhone app that calls `stat`
    /// must state a required reason for it (`PrivacyInfo.xcprivacy`).
    pub fn in_folder(folder: &Path) -> FolderAssets {
        let root = std::fs::canonicalize(folder)
            .ok()
            .and_then(|real| real.into_os_string().into_string().ok())
            .filter(|real| !real.ends_with(std::path::MAIN_SEPARATOR));
        FolderAssets {
            root,
            files: HostFiles::new(),
        }
    }

    /// Whether there is something to read from at the folder's place. It is `true` for a file
    /// there too, as nothing asks what it is; then every read is not found.
    pub fn has_folder(&self) -> bool {
        self.root.is_some()
    }
}

impl AssetReader for FolderAssets {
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
fn read_in(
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
    let resolved = system::resolve_in(root, path)?;
    system::read_resolved(files, &resolved, max_bytes, cancel)
}

/// `root` and `path` in one text, with `separator` between them and in place of each `/` of `path`
/// (a `/` separates nothing in Windows' `\\?\` form). It is made at its whole length at once, so no
/// regrowth leaves an unwiped copy of the path.
fn joined(root: &str, separator: char, path: &str) -> Zeroizing<String> {
    debug_assert!(separator.is_ascii(), "a separator is one byte, as `/` is");
    let len = root.len() + 1 + path.len();
    let mut joined = Zeroizing::new(String::with_capacity(len));
    joined.push_str(root);
    joined.push(separator);
    joined.extend(path.chars().map(|c| if c == '/' { separator } else { c }));
    joined
}

/// `path` with its links resolved. A `root` or a folder of the path that is a file holds no
/// asset: not found.
fn resolved(path: &str) -> Result<Zeroizing<String>, ImageError> {
    let real = std::fs::canonicalize(path).map_err(|error| missing_or_io(&error))?;
    // Wiped also when it is not UTF-8.
    match real.into_os_string().into_string() {
        Ok(real) => Ok(Zeroizing::new(real)),
        Err(real) => {
            drop(Zeroizing::new(real.into_encoded_bytes()));
            Err(ImageError::Io)
        }
    }
}

/// What a failed look at a path answers.
fn missing_or_io(error: &std::io::Error) -> ImageError {
    match error.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => ImageError::NotFound,
        _ => ImageError::Io,
    }
}

#[cfg(test)]
mod tests;
