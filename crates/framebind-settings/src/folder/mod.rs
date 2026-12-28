//! A settings file on disk.
//!
//! A save creates `<name>.settings.<process id>-<random>-<count>.tmp`, syncs it and renames it over
//! `<name>.settings`. The name is new each time and opened with `create_new`, so a leftover file
//! blocks no save and a planted link is not followed. The random part tells apart two sandboxes
//! that share a folder and have the same process id.
//!
//! An open removes the temporary files of other processes. A process that loses its file this way
//! writes it once more.

// Also built for tests on the Mac, which has the same flags.
#[cfg(any(target_os = "ios", all(test, target_os = "macos")))]
mod reach_by_open;
#[cfg(not(target_os = "ios"))]
mod reach_by_status;
#[cfg(test)]
mod tests;

use std::collections::hash_map::RandomState;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(target_os = "ios")]
use reach_by_open as reach;
#[cfg(not(target_os = "ios"))]
use reach_by_status as reach;

use crate::SettingsError;
use crate::format::{Entries, MAX_SETTINGS_FILE_BYTES};
use crate::names::is_file_name;

/// How often one save writes its file. The second try is for a file that was gone at the rename.
const MAX_RENAME_TRIES: usize = 2;

/// How many names one write tries for its temporary file.
const MAX_TEMPORARY_NAMES: usize = 16;

/// How many folder entries one open checks for old temporary files.
const MAX_SWEPT_ENTRIES: usize = 1_024;

/// How this process's temporary files start after `<name>.settings.`: its id and 64 random bits.
static OWN_NAMES: LazyLock<String> = LazyLock::new(|| {
    let random = RandomState::new().build_hasher().finish();
    format!("{}-{random:016x}-", process::id())
});

static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);

/// A point of a save where a test can end the process or fail the save.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// The temporary file exists and is empty.
    Created,
    Written,
    /// The sync returned. An error from the hook stands in for the system's.
    SyncAnswered,
    Synced,
    Renamed,
}

#[cfg(test)]
type Hook = std::sync::Arc<dyn Fn(Step) -> io::Result<()> + Send + Sync>;

/// One settings file. No `Debug`, so its paths are never printed.
pub(crate) struct SettingsFile {
    folder: PathBuf,
    file_name: String,
    #[cfg(test)]
    hook: std::sync::Mutex<Option<Hook>>,
}

impl SettingsFile {
    /// The file `name` in `folder`. Does not touch the disk.
    pub(crate) fn new(folder: &Path, name: &str) -> Result<SettingsFile, SettingsError> {
        if !is_file_name(name) {
            return Err(SettingsError::BadName);
        }
        let folder = std::path::absolute(folder).map_err(|_| SettingsError::Io)?;
        Ok(SettingsFile {
            // Drops a trailing slash, which would make `symlink_metadata` follow a link.
            folder: folder.components().collect(),
            file_name: format!("{name}.settings"),
            #[cfg(test)]
            hook: std::sync::Mutex::new(None),
        })
    }

    fn path(&self) -> PathBuf {
        self.folder.join(&self.file_name)
    }

    /// The file's path with links resolved, so two routes to one file compare equal. The path stays
    /// the same when a save makes the missing folders.
    pub(crate) fn resolved_path(&self) -> PathBuf {
        let resolved = self.folder.ancestors().find_map(|above| {
            let missing = self.folder.strip_prefix(above).ok()?;
            Some(fs::canonicalize(above).ok()?.join(missing))
        });
        resolved
            .unwrap_or_else(|| self.folder.clone())
            .join(&self.file_name)
    }

    /// Refuses a folder that is a link or another user's. A missing folder is fine.
    pub(crate) fn check(&self) -> Result<(), SettingsError> {
        reach::check_folder_at(&self.folder)
    }

    /// The settings in the file, or none when there is no file.
    pub(crate) fn read(&self) -> Result<Entries, SettingsError> {
        let Some(file) = reach::open_to_read(&self.path())? else {
            return Ok(Entries::default());
        };
        let mut bytes = Vec::new();
        // One byte past the limit, so `decode` sees that the file is too large.
        file.take(MAX_SETTINGS_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(reach::as_read_error)?;
        Entries::decode(&bytes)
    }

    /// Replaces the file with `bytes`, whole or not at all. After `Ok` the file and its name are
    /// synced, where the file system can sync.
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
        reach::prepare_folder(&self.folder)?;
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

    /// Removes the temporary files that other processes left. One that cannot be removed does no
    /// harm.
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

    /// Whether `name` is a temporary file of these settings from another process.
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

/// Removes the file on drop. After the rename there is nothing left to remove.
struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// A refused folder keeps its own error through `io::Error`.
fn as_settings_error(error: io::Error) -> SettingsError {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<SettingsError>())
        .copied()
        .unwrap_or(SettingsError::Io)
}

/// Accepts a file system that cannot sync, such as a network home on a Mac.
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

/// Syncs a rename in `folder`.
#[cfg(unix)]
fn sync_folder(folder: &Path) -> io::Result<()> {
    synced_where_possible(File::open(folder)?.sync_all())
}

/// Windows does not open a folder as a file.
#[cfg(not(unix))]
fn sync_folder(_folder: &Path) -> io::Result<()> {
    Ok(())
}
