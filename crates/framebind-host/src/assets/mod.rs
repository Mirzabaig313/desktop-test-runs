//! Reads an app's own pictures from its assets folder.
//!
//! A path is refused unless it lies below the folder both as written and with its links resolved,
//! so neither `..` nor a link leads out. [`HostFiles`] then reads the file. Paths built here are
//! wiped on drop.
//!
//! Windows is stricter, so that an asset that loads there loads everywhere. It refuses `\`, names
//! that Windows would read as another file, and names in another case. It also refuses every link
//! on the way, since following one to a network share would make Windows sign in to that machine.
//!
//! A path is checked and then opened. Someone who can write the folder can swap a file in between,
//! but could replace the picture anyway.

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

/// Reads assets below one folder. Without a folder every read is [`ImageError::NotFound`].
#[derive(Default)]
pub struct FolderAssets {
    /// Absolute, with links resolved.
    root: Option<String>,
    files: HostFiles,
}

impl FolderAssets {
    /// Reads the assets of the running program: `assets` beside it or, on Linux for a program in a
    /// folder named `bin`, `../share/<app_id>/assets`. The folder is found once, from the program's
    /// resolved path, so no environment variable can move it. On Windows a folder that is a link is
    /// ignored.
    pub fn of_program(app_id: &str) -> FolderAssets {
        places::program_assets(app_id)
            .map(|folder| FolderAssets::in_program_folder(&folder))
            .unwrap_or_default()
    }

    fn in_program_folder(folder: &Path) -> FolderAssets {
        if system::may_follow(folder) {
            FolderAssets::in_folder(folder)
        } else {
            FolderAssets::default()
        }
    }

    /// Reads assets below `folder`. If it does not exist, is not UTF-8 or is a file system's root,
    /// every read is [`ImageError::NotFound`]. Whether it is a file is not checked here, since
    /// `stat` is a required-reason API on an iPhone.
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

    /// Whether something exists at the folder's place. Also `true` for a file, below which no read
    /// succeeds.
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

/// Reads the asset at `path` below `root`, which is absolute and resolved.
///
/// # Errors
///
/// [`ImageError::Malformed`] for a path that is absolute or has an empty, `.` or `..` part,
/// [`ImageError::NotFound`] when there is no such file, [`ImageError::Io`] when a link leads out of
/// `root`, and the errors of [`HostFiles`].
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

/// Joins `root` and `path`, with `separator` for each `/`: Windows' `\\?\` form does not take `/`.
/// Allocated at full length, so that growing leaves no unwiped copy.
fn joined(root: &str, separator: char, path: &str) -> Zeroizing<String> {
    debug_assert!(separator.is_ascii(), "a separator is one byte, as `/` is");
    let len = root.len() + 1 + path.len();
    let mut joined = Zeroizing::new(String::with_capacity(len));
    joined.push_str(root);
    joined.push(separator);
    joined.extend(path.chars().map(|c| if c == '/' { separator } else { c }));
    joined
}

/// `path` with its links resolved.
fn resolved(path: &str) -> Result<Zeroizing<String>, ImageError> {
    let real = std::fs::canonicalize(path).map_err(|error| missing_or_io(&error))?;
    // Wiped even if it is not UTF-8.
    match real.into_os_string().into_string() {
        Ok(real) => Ok(Zeroizing::new(real)),
        Err(real) => {
            drop(Zeroizing::new(real.into_encoded_bytes()));
            Err(ImageError::Io)
        }
    }
}

fn missing_or_io(error: &std::io::Error) -> ImageError {
    match error.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => ImageError::NotFound,
        _ => ImageError::Io,
    }
}

#[cfg(test)]
mod tests;
