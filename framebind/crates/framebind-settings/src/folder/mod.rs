//! A settings file on disk: its folder, the read, and the save that leaves the old file or the new
//! one.
//!
//! A save writes `<name>.settings.<process id>-<random>-<count>.tmp`, made with "must not exist",
//! syncs it, and renames it over `<name>.settings`. The name is new each time, so a file left by a
//! killed process stops no later save, two processes never write into one file, and a link that
//! lies in the place of a temporary file is not followed. The random part is one for the process:
//! two sandboxes that share a folder can have the same process id.
//!
//! Opening the settings removes the temporary files of other processes. When that takes away the
//! file another process is about to rename, that process finds it gone and saves once more.

#[cfg(test)]
mod tests;

use std::collections::hash_map::RandomState;
use std::ffi::OsStr;
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::SettingsError;
use crate::format::{Entries, MAX_SETTINGS_FILE_BYTES};
use crate::names::is_file_name;

/// How often one save writes its file: again when the file was gone at the rename.
const MAX_RENAME_TRIES: usize = 2;

/// How many names one write tries for its temporary file. A name is taken only when someone
/// put something there.
const MAX_TEMPORARY_NAMES: usize = 16;

/// How many entries of the folder one open looks at for old temporary files. The rest wait for a
/// later open; they stop no save.
const MAX_SWEPT_ENTRIES: usize = 1_024;

/// The start of this process's temporary names, after the file's own: its id and 64 random bits.
static OWN_NAMES: LazyLock<String> = LazyLock::new(|| {
    let random = RandomState::new().build_hasher().finish();
    format!("{}-{random:016x}-", process::id())
});

/// The count in the next temporary file's name, one for the process.
static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);

/// A point of a save where a test may end the process or make the save fail.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// The temporary file exists and is empty.
    Created,
    /// The temporary file has its bytes, not synced.
    Written,
    /// The system answered the sync of the temporary file; an error here is that answer.
    SyncAnswered,
    /// The temporary file is synced and closed.
    Synced,
    /// The new file has the settings file's name.
    Renamed,
}

#[cfg(test)]
type Hook = std::sync::Arc<dyn Fn(Step) -> io::Result<()> + Send + Sync>;

/// One settings file. It has no `Debug`: its paths are never printed.
pub(crate) struct SettingsFile {
    folder: PathBuf,
    /// `<name>.settings`.
    file_name: String,
    #[cfg(test)]
    hook: std::sync::Mutex<Option<Hook>>,
}

impl SettingsFile {
    /// The file `name` of `folder`. Touches no disk.
    pub(crate) fn new(folder: &Path, name: &str) -> Result<SettingsFile, SettingsError> {
        if !is_file_name(name) {
            return Err(SettingsError::BadName);
        }
        let folder = std::path::absolute(folder).map_err(|_| SettingsError::Io)?;
        Ok(SettingsFile {
            // Without a slash at the end, which would make `symlink_metadata` follow a link.
            folder: folder.components().collect(),
            file_name: format!("{name}.settings"),
            #[cfg(test)]
            hook: std::sync::Mutex::new(None),
        })
    }

    fn path(&self) -> PathBuf {
        self.folder.join(&self.file_name)
    }

    /// The file's path with every link above it followed, so two ways to one file have one path.
    /// It is the same before and after a save makes the folders that are missing.
    pub(crate) fn resolved_path(&self) -> PathBuf {
        let resolved = self.folder.ancestors().find_map(|above| {
            let missing = self.folder.strip_prefix(above).ok()?;
            Some(fs::canonicalize(above).ok()?.join(missing))
        });
        resolved
            .unwrap_or_else(|| self.folder.clone())
            .join(&self.file_name)
    }

    /// Refuses a folder that is a link or not the user's own. A missing one is good: a save makes
    /// it.
    pub(crate) fn check(&self) -> Result<(), SettingsError> {
        match fs::symlink_metadata(&self.folder) {
            Ok(folder) => check_folder(&folder),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(_) => Err(SettingsError::Io),
        }
    }

    /// The settings in the file; none when there is no file.
    pub(crate) fn read(&self) -> Result<Entries, SettingsError> {
        let path = self.path();
        match fs::symlink_metadata(&path) {
            // A link, a folder or a pipe is not what a save leaves, and opening a pipe can wait
            // for ever.
            Ok(file) if !file.is_file() => return Err(SettingsError::Corrupt),
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Entries::default()),
            Err(_) => return Err(SettingsError::Io),
        }
        let mut bytes = Vec::new();
        File::open(&path)
            // One byte more than a file may have shows the reader that the file is too large.
            .and_then(|file| {
                file.take(MAX_SETTINGS_FILE_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|_| SettingsError::Io)?;
        Entries::decode(&bytes)
    }

    /// Puts `bytes` in the place of the file, whole or not at all. When it answers `Ok`, the file
    /// and its name are on disk, where the file system can sync them.
    pub(crate) fn replace(&self, bytes: &[u8]) -> Result<(), SettingsError> {
        for _ in 1..MAX_RENAME_TRIES {
            match self.replace_once(bytes) {
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                done => return done.map_err(as_settings_error),
            }
        }
        self.replace_once(bytes).map_err(as_settings_error)
    }

    fn replace_once(&self, bytes: &[u8]) -> io::Result<()> {
        make_folder(&self.folder)?;
        check_folder(&fs::symlink_metadata(&self.folder)?).map_err(io::Error::other)?;
        let (temporary, mut file) = self.create_temporary()?;
        #[cfg(test)]
        self.reach(Step::Created)?;
        file.write_all(bytes)?;
        #[cfg(test)]
        self.reach(Step::Written)?;
        let answer = file.sync_all();
        #[cfg(test)]
        let answer = self.reach(Step::SyncAnswered).and(answer);
        synced_where_possible(answer)?;
        drop(file);
        #[cfg(test)]
        self.reach(Step::Synced)?;
        fs::rename(&temporary.0, self.path())?;
        #[cfg(test)]
        self.reach(Step::Renamed)?;
        sync_folder(&self.folder)
    }

    /// A new, empty file with a name that nothing had.
    fn create_temporary(&self) -> io::Result<(Temporary, File)> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut taken = io::Error::from(ErrorKind::AlreadyExists);
        for _ in 0..MAX_TEMPORARY_NAMES {
            let count = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
            let path = self.folder.join(self.temporary_name(count));
            match options.open(&path) {
                Ok(file) => return Ok((Temporary(path), file)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => taken = error,
                Err(error) => return Err(error),
            }
        }
        Err(taken)
    }

    fn temporary_name(&self, count: u64) -> String {
        format!("{}.{}{count}.tmp", self.file_name, *OWN_NAMES)
    }

    /// Removes the temporary files that other processes left. One that cannot be removed stays:
    /// it stops no save.
    pub(crate) fn remove_old_temporaries(&self) {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return;
        };
        for entry in entries.take(MAX_SWEPT_ENTRIES).flatten() {
            if self.is_temporary(&entry.file_name()) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Whether `name` is `<name>.settings.<digits>-<16 hex digits>-<digits>.tmp` of this file, and
    /// not of this process, which may be about to rename it.
    fn is_temporary(&self, name: &OsStr) -> bool {
        let is_number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        let is_random = |text: &str| {
            text.len() == 16 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        };
        let parts = name.to_str().and_then(|name| {
            name.strip_prefix(self.file_name.as_str())?
                .strip_prefix('.')?
                .strip_suffix(".tmp")
        });
        parts.is_some_and(|parts| {
            let mut each = parts.split('-');
            each.next().is_some_and(is_number)
                && each.next().is_some_and(is_random)
                && each.next().is_some_and(is_number)
                && each.next().is_none()
                && !parts.starts_with(OWN_NAMES.as_str())
        })
    }

    /// Calls `hook` at each [`Step`] of every later save.
    #[cfg(test)]
    pub(crate) fn on_step(&self, hook: impl Fn(Step) -> io::Result<()> + Send + Sync + 'static) {
        *self.hook.lock().expect("no hook panics under the lock") = Some(std::sync::Arc::new(hook));
    }

    #[cfg(test)]
    fn reach(&self, step: Step) -> io::Result<()> {
        let hook = self
            .hook
            .lock()
            .expect("no hook panics under the lock")
            .clone();
        hook.map_or(Ok(()), |hook| hook(step))
    }
}

/// A temporary file's path. Its drop removes the file, which after the rename is gone already.
struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The settings error that a failed save answers: a refused folder keeps its own.
fn as_settings_error(error: io::Error) -> SettingsError {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<SettingsError>())
        .copied()
        .unwrap_or(SettingsError::Io)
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
fn check_owner(folder: &Metadata, user_id: u32) -> Result<(), SettingsError> {
    if std::os::unix::fs::MetadataExt::uid(folder) == user_id {
        Ok(())
    } else {
        Err(SettingsError::FolderRefused)
    }
}

/// The user this process makes files as. The standard library has no call for it, so this reads
/// the owner of a pipe the process just made.
#[cfg(unix)]
fn own_user_id() -> io::Result<u32> {
    let (reader, _writer) = io::pipe()?;
    let pipe = File::from(std::os::fd::OwnedFd::from(reader)).metadata()?;
    Ok(std::os::unix::fs::MetadataExt::uid(&pipe))
}

/// The `answer` to a sync. A file system that cannot sync says so (a Mac's network home, for a
/// file), and then the save is as safe as that file system makes it.
fn synced_where_possible(answer: io::Result<()>) -> io::Result<()> {
    match answer {
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::InvalidInput | ErrorKind::Unsupported
            ) =>
        {
            Ok(())
        }
        answer => answer,
    }
}

/// Brings a rename in `folder` to the disk.
#[cfg(unix)]
fn sync_folder(folder: &Path) -> io::Result<()> {
    synced_where_possible(File::open(folder)?.sync_all())
}

/// Windows opens no folder as a file, so there is nothing to sync.
#[cfg(not(unix))]
fn sync_folder(_folder: &Path) -> io::Result<()> {
    Ok(())
}
