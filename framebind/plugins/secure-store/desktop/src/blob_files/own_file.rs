//! The file that a put writes: open from its making until it has the secret's name, so on Windows
//! nobody else can open it, take it away or delete it in between.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(not(windows))]
use stand_in as system;
#[cfg(windows)]
use system_files as system;

/// A new file under a temporary name. Its drop removes it, unless it was renamed.
pub(super) struct OwnFile {
    file: File,
    path: PathBuf,
    is_renamed: bool,
}

impl OwnFile {
    /// Makes the file `path`, which must not exist.
    pub(super) fn create(path: PathBuf) -> io::Result<OwnFile> {
        Ok(OwnFile {
            file: system::create(&path)?,
            path,
            is_renamed: false,
        })
    }

    pub(super) fn file(&mut self) -> &mut File {
        &mut self.file
    }

    /// Gives the file the name `to`, in the place of the file that has it.
    pub(super) fn rename(&mut self, to: &Path) -> io::Result<()> {
        system::rename(&self.file, &self.path, to)?;
        self.is_renamed = true;
        Ok(())
    }
}

impl Drop for OwnFile {
    /// A file that cannot be removed stops no put. The first call of a later run removes it.
    fn drop(&mut self) {
        if !self.is_renamed {
            let _ = system::delete(&self.file, &self.path);
        }
    }
}

/// Removes the temporary file `path` that some put left. On Windows it is refused while a put has
/// it open.
pub(super) fn remove_left(path: &Path) -> io::Result<()> {
    system::remove_left(path)
}

#[cfg(windows)]
mod system_files {
    use super::{File, Path, io};
    use crate::win32::files;

    pub(super) use files::create;

    pub(super) fn rename(file: &File, _: &Path, to: &Path) -> io::Result<()> {
        files::rename(file, to)
    }

    pub(super) fn delete(file: &File, _: &Path) -> io::Result<()> {
        files::delete(file)
    }

    pub(super) fn remove_left(path: &Path) -> io::Result<()> {
        files::delete(&files::open_to_delete(path)?)
    }
}

/// For the tests on other systems, by name: there a clean-up can take a file away that is written.
#[cfg(not(windows))]
mod stand_in {
    use std::fs;

    use super::{File, Path, io};

    pub(super) fn create(path: &Path) -> io::Result<File> {
        File::create_new(path)
    }

    pub(super) fn rename(_: &File, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    pub(super) fn delete(_: &File, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    pub(super) fn remove_left(path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }
}
