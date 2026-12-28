//! Opens the folder and the file on an iPhone, without asking for a file's status.
//!
//! Apple wants a declared reason for `stat` and its relatives, and `framebind build` refuses an app
//! that links one without it. `std::fs::create_dir` links one too, so nothing here makes a missing
//! folder. The folder's owner is not checked: no other app can reach an app's folders.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::SettingsError;

/// From `sys/fcntl.h`.
const O_NONBLOCK: i32 = 0x0004;
const O_NOFOLLOW: i32 = 0x0100;
const O_DIRECTORY: i32 = 0x0010_0000;
/// From `sys/errno.h`: `O_NOFOLLOW` met a link.
const ELOOP: i32 = 62;

fn open_with(path: &Path, flags: i32) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(flags).open(path)
}

fn is_link(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ELOOP)
}

/// Refuses a link and anything that is no folder. A missing folder is fine: there are no settings
/// yet.
pub(super) fn check_folder_at(folder: &Path) -> Result<(), SettingsError> {
    match open_with(folder, O_DIRECTORY | O_NOFOLLOW) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) if is_link(&error) || error.kind() == ErrorKind::NotADirectory => {
            Err(SettingsError::FolderRefused)
        }
        Err(_) => Err(SettingsError::Io),
    }
}

/// The open file, or `None` when there is none. A pipe opens at once and reads as empty, which is
/// not a valid settings file.
pub(super) fn open_to_read(path: &Path) -> Result<Option<File>, SettingsError> {
    match open_with(path, O_NOFOLLOW | O_NONBLOCK) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) if is_link(&error) => Err(SettingsError::Corrupt),
        Err(_) => Err(SettingsError::Io),
    }
}

/// A folder opens like a file and fails at the first read.
pub(super) fn as_read_error(error: io::Error) -> SettingsError {
    if error.kind() == ErrorKind::IsADirectory {
        SettingsError::Corrupt
    } else {
        SettingsError::Io
    }
}

/// As [`check_folder_at`], but a missing folder is an error.
pub(super) fn prepare_folder(folder: &Path) -> io::Result<()> {
    check_folder_at(folder).map_err(io::Error::other)?;
    open_with(folder, O_DIRECTORY | O_NOFOLLOW).map(drop)
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
