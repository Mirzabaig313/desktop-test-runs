//! How a settings file and its folder are looked at before they are used: by the status that the
//! system gives for the path itself, no link followed.

use std::fs::{self, DirBuilder, File, Metadata};
use std::io::{self, ErrorKind};
use std::path::Path;

use crate::SettingsError;

/// Refuses a folder that is a link or not the user's own. A missing one is good: a save makes it.
pub(super) fn check_folder_at(folder: &Path) -> Result<(), SettingsError> {
    match fs::symlink_metadata(folder) {
        Ok(folder) => check_folder(&folder),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err(SettingsError::Io),
    }
}

/// The file at `path`, open; `None` when there is none.
pub(super) fn open_to_read(path: &Path) -> Result<Option<File>, SettingsError> {
    match fs::symlink_metadata(path) {
        // A link, a folder or a pipe is not what a save leaves, and opening a pipe can wait for
        // ever.
        Ok(file) if !file.is_file() => Err(SettingsError::Corrupt),
        Ok(_) => File::open(path).map(Some).map_err(|_| SettingsError::Io),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(SettingsError::Io),
    }
}

/// What a failed read of an open file answers.
pub(super) fn as_read_error(_: io::Error) -> SettingsError {
    SettingsError::Io
}

/// Makes the folder ready for a save, or refuses it.
pub(super) fn prepare_folder(folder: &Path) -> io::Result<()> {
    make_folder(folder)?;
    check_folder(&fs::symlink_metadata(folder)?).map_err(io::Error::other)
}

/// Makes `folder` and the folders above it that are missing, each for its owner only on Unix
/// systems. A folder that is there stays as it is.
fn make_folder(folder: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

/// Refuses a folder that is a link, that is no folder, or that belongs to another user. `folder`
/// is what the path itself names, no link followed.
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

/// The user this process makes files as. The standard library has no call for it, so this reads
/// the owner of a pipe the process just made.
#[cfg(unix)]
pub(super) fn own_user_id() -> io::Result<u32> {
    let (reader, _writer) = io::pipe()?;
    let pipe = File::from(std::os::fd::OwnedFd::from(reader)).metadata()?;
    Ok(std::os::unix::fs::MetadataExt::uid(&pipe))
}
