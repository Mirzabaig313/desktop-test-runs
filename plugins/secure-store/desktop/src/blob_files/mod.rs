//! The files of an app's secrets on Windows, one for each secret:
//! `<local app data>\<folder>\secure-store\s-<name>.blob`. What is in a file is for
//! [`blob`](crate::blob) to say.
//!
//! **A put** writes `s-<name>.<process id>-<count>.tmp`, made with "must not exist" and shared with
//! nobody, syncs it, looks once more whether a newer version of the app wrote the secret's file,
//! and renames the new file over it. So a process that ends at any point leaves the old file or the
//! new one whole, and at most one temporary file. The name of a temporary file is new each time: a
//! file that was left stops no later put, and two processes never write into one.
//!
//! **The new file stays open from its making to its last name** ([`own_file`]). On Windows it is
//! renamed through that handle, which is a write-through one, so NTFS has the rename on the disk
//! before the put answers, where the disk obeys.
//!
//! **The first call of a run** removes temporary files that no process holds open: those of a put
//! that did not end. It opens each one shared with nobody and deletes it through that handle, so a
//! file that another process is about to rename is not touched. A file with this process's own id
//! is left alone. A delete does the same for the temporary files of its secret.
//!
//! **A file that another program holds,** as a virus scanner or an indexer does for a moment, is
//! tried again. One call waits [`MAX_HELD_WAITS`] times in all, whatever it waits for. Then it is
//! `Io`, and what is held is as it was.
//!
//! **"Nothing there" is said only when it is certain:** the file is not found, and each folder on
//! the way is one that can be read or is certainly not there itself.

use std::cell::Cell;
use std::fs::{self, DirEntry, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_plugin_secure_store::CALL_DEADLINE_MS;
use framebind_plugin_secure_store::platform::ErrorCode;

use crate::app_id::AppId;
use crate::blob::{KIND_BYTES, Kind, MAX_BLOB_FILE_BYTES};
use own_file::OwnFile;

pub(crate) mod names;
mod own_file;

#[cfg(test)]
pub(crate) mod tests;

/// The folder of the secrets, in the app's own.
const FOLDER: &str = "secure-store";

/// How often one put writes its file: again when its folder, or on another system than Windows the
/// file, was gone.
const MAX_WRITES: usize = 2;

/// How many names one put tries for its temporary file. A name is taken only when something was put
/// there.
const MAX_TEMPORARY_NAMES: usize = 16;

/// How often one call waits for files that another program holds, all its steps together.
const MAX_HELD_WAITS: u32 = 40;

/// How long it waits each time, in milliseconds.
const HELD_WAIT_MS: u32 = 50;

/// How many calls on the files the engine makes for a put: what is there, how many, and the put.
const CALLS_OF_A_PUT: u32 = 3;

// The app waits for a put, waits and work together, for `CALL_DEADLINE_MS`.
const _: () = assert!(CALLS_OF_A_PUT * MAX_HELD_WAITS * HELD_WAIT_MS <= CALL_DEADLINE_MS * 6 / 10);

/// How many entries of the folder the first call of a run looks at for old temporary files. The
/// rest wait for a later run; they stop no put.
const MAX_SWEPT_ENTRIES: usize = 1_024;

/// Windows' codes for a file that another program holds: `ERROR_ACCESS_DENIED`, also for a file
/// that is deleted and still open, `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`.
const HELD: [i32; 3] = [5, 32, 33];

/// The count in the next temporary file's name, one for the process.
static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);

/// Gives the folder that the app's own lies in, or the answer when there is none now.
pub(crate) type FindBase = Box<dyn Fn() -> Result<PathBuf, ErrorCode> + Send + Sync>;

/// A point of a call on the files. In a test the process can end there, or the step can fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// The folder that the app's own lies in is about to be looked for.
    Base,
    /// The secret's file is about to be opened to read.
    Open,
    /// The folder is about to be listed.
    List,
    /// The folder is about to be made.
    MakeFolder,
    /// The temporary file is there and empty.
    Created,
    /// It has its bytes, not synced.
    Written,
    /// It is synced.
    Synced,
    /// It is about to be renamed; again for each try.
    Rename,
    /// The new file has the secret's name.
    Renamed,
    /// The file of a secret is about to be removed; again for each try.
    Remove,
    /// The same for a temporary file, in a clear or a delete.
    RemoveLeft,
}

#[cfg(test)]
type Hook = std::sync::Arc<dyn Fn(Step) -> io::Result<()> + Send + Sync>;

/// The files of one app. It has no `Debug`: its paths are never printed.
pub(crate) struct BlobFiles {
    find_base: FindBase,
    /// The app's folder in the base.
    app_folder: String,
    has_swept: Mutex<bool>,
    /// Waits for a file that is held.
    pause: Box<dyn Fn(Duration) + Send + Sync>,
    #[cfg(test)]
    hook: Mutex<Option<Hook>>,
}

/// Why a step stopped.
enum Stop {
    Failed(io::Error),
    Answer(ErrorCode),
}

impl From<io::Error> for Stop {
    fn from(error: io::Error) -> Stop {
        Stop::Failed(error)
    }
}

impl From<Stop> for ErrorCode {
    fn from(stop: Stop) -> ErrorCode {
        match stop {
            Stop::Failed(_) => ErrorCode::Io,
            Stop::Answer(code) => code,
        }
    }
}

impl BlobFiles {
    /// The files of `app` in the folder that `find_base` gives. It touches no disk.
    pub(crate) fn new(app: &AppId, find_base: FindBase) -> BlobFiles {
        BlobFiles {
            find_base,
            app_folder: names::app_folder(app.as_str()),
            has_swept: Mutex::new(false),
            pause: Box::new(thread::sleep),
            #[cfg(test)]
            hook: Mutex::new(None),
        }
    }

    /// Whether the folder that the app's own lies in is there now.
    pub(crate) fn check_base(&self) -> Result<(), ErrorCode> {
        self.reach(Step::Base).map_err(|_| ErrorCode::Io)?;
        let base = (self.find_base)()?;
        match fs::metadata(base) {
            Ok(found) if found.is_dir() => Ok(()),
            _ => Err(ErrorCode::Unavailable),
        }
    }

    /// The kind of the file of `name`; `None` when there is none. It reads no more than the kind.
    pub(crate) fn kind(&self, name: &str) -> Result<Option<Kind>, ErrorCode> {
        let folder = self.folder()?;
        let Some((_, start)) = self.open(&folder, name)? else {
            return Ok(None);
        };
        Kind::of(&start).map(Some)
    }

    /// The whole file of `name`; `None` when there is none. `check` is asked about its kind before
    /// more than that is read.
    pub(crate) fn read(
        &self,
        name: &str,
        check: impl Fn(Kind) -> Result<(), ErrorCode>,
    ) -> Result<Option<Vec<u8>>, ErrorCode> {
        let folder = self.folder()?;
        let Some((file, mut bytes)) = self.open(&folder, name)? else {
            return Ok(None);
        };
        check(Kind::of(&bytes)?)?;
        let len = file.metadata().map_err(|_| ErrorCode::Io)?.len();
        if len > MAX_BLOB_FILE_BYTES as u64 {
            return Err(ErrorCode::Corrupt);
        }
        // One byte more than a file may have, so one that grew meanwhile is seen as too large.
        let rest = (MAX_BLOB_FILE_BYTES + 1 - bytes.len()) as u64;
        file.take(rest)
            .read_to_end(&mut bytes)
            .map_err(|_| ErrorCode::Io)?;
        Ok(Some(bytes))
    }

    /// How many secrets are kept, those of an unknown version too.
    pub(crate) fn count(&self) -> Result<usize, ErrorCode> {
        let folder = self.folder()?;
        let mut count = 0;
        for entry in self.entries(&folder)?.into_iter().flatten() {
            let entry = entry.map_err(|_| ErrorCode::Io)?;
            count += usize::from(names::is_secret(&entry.file_name()));
        }
        Ok(count)
    }

    /// Puts `bytes` in the place of the file of `name`, whole or not at all. A file of an unknown
    /// version stays.
    pub(crate) fn replace(&self, name: &str, bytes: &[u8]) -> Result<(), ErrorCode> {
        let folder = self.folder()?;
        for _ in 1..MAX_WRITES {
            match self.replace_once(&folder, name, bytes) {
                Err(Stop::Failed(error)) if error.kind() == ErrorKind::NotFound => {}
                done => return done.map_err(ErrorCode::from),
            }
        }
        self.replace_once(&folder, name, bytes)
            .map_err(ErrorCode::from)
    }

    /// Removes the file of `name`, and what a put of it left whose process is gone; whether the
    /// file was there.
    pub(crate) fn delete(&self, name: &str) -> Result<bool, ErrorCode> {
        let folder = self.folder()?;
        let removed = match self.remove(&folder, &folder.path.join(names::secret_file(name))) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                folder.check_nothing_there().map(|()| false)
            }
            Err(_) => Err(ErrorCode::Io),
        };
        // Also when the file itself stays: each of these holds a secret too.
        let left = self.delete_left(&folder, name);
        let was_there = removed?;
        left.map(|()| was_there)
    }

    /// Removes the temporary files for the secret `name` by the rule of the [`sweep`]: none of this
    /// process, and none that is held, which is one that another process is writing.
    fn delete_left(&self, folder: &Folder, name: &str) -> Result<(), ErrorCode> {
        for entry in self.entries(folder)?.into_iter().flatten() {
            let entry = entry.map_err(|_| ErrorCode::Io)?;
            let writer = names::temporary_for(&entry.file_name(), name);
            if writer.is_none_or(|id| id == process::id()) {
                continue;
            }
            let removed = self
                .reach(Step::RemoveLeft)
                .and_then(|()| own_file::remove_left(&entry.path()));
            match removed {
                Err(error) if error.kind() != ErrorKind::NotFound && !is_held(&error) => {
                    return Err(ErrorCode::Io);
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Removes the file of every secret, and what puts left. It goes on past a file that cannot be
    /// removed, and says so at the end: also past a temporary one, which holds a secret too.
    pub(crate) fn clear(&self) -> Result<(), ErrorCode> {
        let folder = self.folder()?;
        let mut cleared = Ok(());
        for entry in self.entries(&folder)?.into_iter().flatten() {
            if self.clear_entry(&folder, entry).is_err() {
                cleared = Err(ErrorCode::Io);
            }
        }
        cleared
    }

    fn clear_entry(&self, folder: &Folder, entry: io::Result<DirEntry>) -> io::Result<()> {
        let entry = entry?;
        let name = entry.file_name();
        let removed = if names::is_secret(&name) {
            self.remove(folder, &entry.path())
        } else if names::temporary_of(&name).is_some() {
            self.patiently(folder, || {
                self.reach(Step::RemoveLeft)?;
                own_file::remove_left(&entry.path())
            })
        } else {
            Ok(())
        };
        match removed {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            removed => removed,
        }
    }

    /// The app's folder, after the clean-up of the first call.
    fn folder(&self) -> Result<Folder, ErrorCode> {
        let base = (self.find_base)()?;
        let app = base.join(&self.app_folder);
        let path = app.join(FOLDER);
        let folder = Folder {
            base,
            app,
            path,
            waits_left: Cell::new(MAX_HELD_WAITS),
        };
        let mut has_swept = self
            .has_swept
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !*has_swept {
            *has_swept = sweep(&folder.path);
        }
        Ok(folder)
    }

    /// The file of `name`, with the bytes that say its kind already read from it: fewer when it is
    /// shorter. `None` when there is none.
    fn open(&self, folder: &Folder, name: &str) -> Result<Option<(File, Vec<u8>)>, ErrorCode> {
        let path = folder.path.join(names::secret_file(name));
        let opened = self.patiently(folder, || {
            self.reach(Step::Open)?;
            // A link or a folder is not what a put leaves.
            if fs::symlink_metadata(&path)?.is_file() {
                File::open(&path).map(Some)
            } else {
                Ok(None)
            }
        });
        let mut file = match opened {
            Ok(Some(file)) => file,
            Ok(None) => return Err(ErrorCode::Corrupt),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return folder.check_nothing_there().map(|()| None);
            }
            Err(_) => return Err(ErrorCode::Io),
        };
        let mut start = Vec::with_capacity(KIND_BYTES);
        (&mut file)
            .take(KIND_BYTES as u64)
            .read_to_end(&mut start)
            .map_err(|_| ErrorCode::Io)?;
        Ok(Some((file, start)))
    }

    /// The entries of the folder; `None` when it is not there.
    fn entries(&self, folder: &Folder) -> Result<Option<fs::ReadDir>, ErrorCode> {
        let listed = self.patiently(folder, || {
            self.reach(Step::List)?;
            fs::read_dir(&folder.path)
        });
        match listed {
            Ok(entries) => Ok(Some(entries)),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                folder.check_nothing_there().map(|()| None)
            }
            Err(_) => Err(ErrorCode::Io),
        }
    }

    fn replace_once(&self, folder: &Folder, name: &str, bytes: &[u8]) -> Result<(), Stop> {
        self.reach(Step::MakeFolder)?;
        self.patiently(folder, || fs::create_dir_all(&folder.path))?;
        let mut own = self.create_own(folder, name)?;
        self.reach(Step::Created)?;
        own.file().write_all(bytes)?;
        self.reach(Step::Written)?;
        own.file().sync_all()?;
        self.reach(Step::Synced)?;
        // A newer version of the app can have stored since the engine looked. Its secret would be
        // lost to this older one.
        let there = self.open(folder, name).and_then(|there| match there {
            Some((_, start)) => Kind::of(&start).map(drop),
            None => Ok(()),
        });
        match there {
            // What is damaged is replaced.
            Ok(()) | Err(ErrorCode::Corrupt) => {}
            Err(code) => return Err(Stop::Answer(code)),
        }
        let path = folder.path.join(names::secret_file(name));
        self.patiently(folder, || {
            self.reach(Step::Rename)?;
            own.rename(&path)
        })?;
        self.reach(Step::Renamed)?;
        Ok(())
    }

    /// A new, empty file with a name that nothing had.
    fn create_own(&self, folder: &Folder, name: &str) -> io::Result<OwnFile> {
        let mut taken = io::Error::from(ErrorKind::AlreadyExists);
        for _ in 0..MAX_TEMPORARY_NAMES {
            let count = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
            let file_name = names::temporary_file(name, process::id(), count);
            let path = folder.path.join(file_name);
            match self.patiently(folder, || OwnFile::create(path.clone())) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => taken = error,
                made => return made,
            }
        }
        Err(taken)
    }

    /// Removes the file of a secret.
    fn remove(&self, folder: &Folder, path: &Path) -> io::Result<()> {
        self.patiently(folder, || {
            self.reach(Step::Remove)?;
            fs::remove_file(path)
        })
    }

    /// Runs `step` again while another program holds the file and the call may still wait.
    fn patiently<T>(
        &self,
        folder: &Folder,
        mut step: impl FnMut() -> io::Result<T>,
    ) -> io::Result<T> {
        loop {
            match step() {
                Err(error) if is_held(&error) && folder.may_wait() => {
                    (self.pause)(Duration::from_millis(HELD_WAIT_MS.into()));
                }
                done => return done,
            }
        }
    }

    #[cfg(not(test))]
    fn reach(&self, _: Step) -> io::Result<()> {
        Ok(())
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

    /// Calls `hook` at each [`Step`] of every later call, and waits for no file that is held.
    #[cfg(test)]
    pub(crate) fn on_step(
        &mut self,
        hook: impl Fn(Step) -> io::Result<()> + Send + Sync + 'static,
    ) {
        self.pause = Box::new(|_| {});
        self.hook = Mutex::new(Some(std::sync::Arc::new(hook)));
    }
}

/// Where the files of an app are, for one call.
struct Folder {
    /// The folder of the user's local app data.
    base: PathBuf,
    /// The app's own in it.
    app: PathBuf,
    /// The secrets' in that.
    path: PathBuf,
    /// How often the call may still wait for a file that is held.
    waits_left: Cell<u32>,
}

impl Folder {
    /// Takes one wait off what the call has left.
    fn may_wait(&self) -> bool {
        let left = self.waits_left.get();
        self.waits_left.set(left.saturating_sub(1));
        left > 0
    }

    /// `Ok` when a file that was not found is certainly not there. A base that is missing, and a
    /// folder on the way that is something else or a link to nothing, leave a doubt: an app takes
    /// "nothing there" for a lost secret.
    fn check_nothing_there(&self) -> Result<(), ErrorCode> {
        let is_folder = |path: &Path| fs::metadata(path).is_ok_and(|found| found.is_dir());
        if !is_folder(&self.base) {
            return Err(ErrorCode::Unavailable);
        }
        for path in [&self.app, &self.path] {
            if is_folder(path) {
                continue;
            }
            return match fs::symlink_metadata(path) {
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                _ => Err(ErrorCode::Unavailable),
            };
        }
        Ok(())
    }
}

fn is_held(error: &io::Error) -> bool {
    error
        .raw_os_error()
        .is_some_and(|code| HELD.contains(&code))
}

/// Removes the temporary files in `folder` that no process holds open, but for this process's own;
/// whether it could look. One that stays stops no put.
fn sweep(folder: &Path) -> bool {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => return error.kind() == ErrorKind::NotFound,
    };
    for entry in entries.take(MAX_SWEPT_ENTRIES).flatten() {
        let writer = names::temporary_of(&entry.file_name());
        if writer.is_some_and(|id| id != process::id()) {
            let _ = own_file::remove_left(&entry.path());
        }
    }
    true
}
