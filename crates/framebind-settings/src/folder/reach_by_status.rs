//! Checks the folder and the file by `symlink_metadata` before they are used.

use std::fs::{self, DirBuilder, File, Metadata};
use std::io::{self, ErrorKind};
use std::path::Path;

use crate::SettingsError;

/// Refuses a folder that is a link or another user's. A missing folder is fine: a save makes it.
pub(super) fn check_folder_at(folder: &Path) -> Result<(), SettingsError> {
    match fs::symlink_metadata(folder) {
        Ok(folder) => check_folder(&folder),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err(SettingsError::Io),
    }
}

/// The open file, or `None` when there is none.
pub(super) fn open_to_read(path: &Path) -> Result<Option<File>, SettingsError> {
    match fs::symlink_metadata(path) {
        // A link, a folder or a pipe. Opening a pipe could block forever.
        Ok(file) if !file.is_file() => Err(SettingsError::Corrupt),
        Ok(_) => File::open(path).map(Some).map_err(|_| SettingsError::Io),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(SettingsError::Io),
    }
}

pub(super) fn as_read_error(_: io::Error) -> SettingsError {
    SettingsError::Io
}

pub(super) fn prepare_folder(folder: &Path) -> io::Result<()> {
    make_folder(folder)?;
    check_folder(&fs::symlink_metadata(folder)?).map_err(io::Error::other)
}

/// Makes `folder` and its missing parents, with mode 0700 on Unix. An existing folder keeps its
/// mode.
fn make_folder(folder: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

/// `folder` must come from `symlink_metadata`, so that a link is refused.
fn check_folder(folder: &Metadata) -> Result<(), SettingsError> {
    if !folder.is_dir() {
        return Err(SettingsError::FolderRefused);
    }
    #[cfg(unix)]
    check_owner(folder, own_user_id().map_err(|_| SettingsError::Io)?)?;
    Ok(())
}

#[cfg(unix)]
pub(super) fn check_owner(folder: &Metadata, user_id: u32) -> Result<(), SettingsError> {
    if std::os::unix::fs::MetadataExt::uid(folder) == user_id {
        Ok(())
    } else {
        Err(SettingsError::FolderRefused)
    }
}

/// The user id that new files get. The standard library has no call for it, so this reads the owner
/// of a new pipe.
#[cfg(unix)]
pub(super) fn own_user_id() -> io::Result<u32> {
    let (reader, _writer) = io::pipe()?;
    let pipe = File::from(std::os::fd::OwnedFd::from(reader)).metadata()?;
    Ok(std::os::unix::fs::MetadataExt::uid(&pipe))
}
