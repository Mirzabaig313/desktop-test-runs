//! How a settings file and its folder are looked at on an iPhone: they are opened, with flags that
//! refuse a link and wait for nothing, and nobody asks for their status.
//!
//! `stat` and its relatives are on Apple's list of calls that an app has to give a reason for, and
//! `framebind build` refuses an iPhone app that holds one. `std::fs::create_dir` holds one too, so
//! **the folder has to be there**: this makes none. Whose folder it is is not asked: an app's folders
//! are its own, and no other app can reach them.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::SettingsError;

/// `O_NONBLOCK`, `O_NOFOLLOW` and `O_DIRECTORY` (`usr/include/sys/fcntl.h`).
const O_NONBLOCK: i32 = 0x0004;
const O_NOFOLLOW: i32 = 0x0100;
const O_DIRECTORY: i32 = 0x0010_0000;
/// The path is a link, by `O_NOFOLLOW` (`usr/include/sys/errno.h`).
const ELOOP: i32 = 62;

/// `path` open for reading with `flags`.
fn open_with(path: &Path, flags: i32) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(flags).open(path)
}

fn is_link(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ELOOP)
}

/// Refuses a folder that is a link or no folder. A missing one is good to read: there are no
/// settings yet.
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

/// The file at `path`, open; `None` when there is none. A pipe opens at once and reads as empty, which
/// no settings file is.
pub(super) fn open_to_read(path: &Path) -> Result<Option<File>, SettingsError> {
    match open_with(path, O_NOFOLLOW | O_NONBLOCK) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) if is_link(&error) => Err(SettingsError::Corrupt),
        Err(_) => Err(SettingsError::Io),
    }
}

/// What a failed read of an open file answers: a folder opens, and its read says what it is.
pub(super) fn as_read_error(error: io::Error) -> SettingsError {
    if error.kind() == ErrorKind::IsADirectory {
        SettingsError::Corrupt
    } else {
        SettingsError::Io
    }
}

/// Refuses a folder that a save cannot use, a missing one too.
pub(super) fn prepare_folder(folder: &Path) -> io::Result<()> {
    check_folder_at(folder).map_err(io::Error::other)?;
    open_with(folder, O_DIRECTORY | O_NOFOLLOW).map(drop)
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
