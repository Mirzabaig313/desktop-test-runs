//! The settings files that are open in this process, so that a second open of a file shares the
//! state of the first.
//!
//! One `Mutex` holds a map from each file's resolved path to its state, held weakly: a state lives
//! while a handle or its saver does. It is held for a look or a change of the map only, never for
//! file work, and never together with a state's own lock.
//!
//! Two opens at once may both read the file. The first to come back makes the state, and the other
//! takes it. When that state was made, saved and dropped before the other came back, what the
//! other read may be old, so it reads again.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use super::saver::Shared;
use crate::SettingsError;
use crate::folder::SettingsFile;
use crate::format::Entries;

/// How often one open reads its file. It reads again only when others opened the same file, and
/// dropped it, during the read; past this it answers [`SettingsError::Io`].
const MAX_OPEN_TRIES: usize = 8;

static OPENED: Mutex<BTreeMap<PathBuf, Opened>> = Mutex::new(BTreeMap::new());

/// One file of the map. It goes when its state is gone and no open reads the file.
#[derive(Default)]
struct Opened {
    shared: Weak<Shared>,
    /// How many states the file has had since this entry was made.
    states: u64,
    /// How many opens read the file now.
    readers: usize,
}

/// No code of an app runs under the lock, so its state is whole when a thread panicked.
fn lock() -> MutexGuard<'static, BTreeMap<PathBuf, Opened>> {
    OPENED.lock().unwrap_or_else(PoisonError::into_inner)
}

fn remove_ended(files: &mut BTreeMap<PathBuf, Opened>) {
    files.retain(|_, opened| opened.readers > 0 || opened.shared.strong_count() > 0);
}

/// One open that reads the file at `path`; its drop ends that, also when the open unwinds.
struct Reading<'a>(&'a Path);

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        let mut files = lock();
        if let Some(opened) = files.get_mut(self.0) {
            opened.readers -= 1;
        }
        remove_ended(&mut files);
    }
}

/// The state of a file, and whether this open made it.
pub(super) enum Found {
    /// The file was open already.
    Live(Arc<Shared>),
    /// The state is new, with what the open loaded.
    New(Arc<Shared>),
}

/// What a new state starts with.
pub(super) enum Loaded {
    /// The settings that the file holds.
    Saved(Entries),
    /// No settings, over a file that may hold some.
    Unsaved,
}

/// The one state of `file` in this process: the live one, or a new one with what `load` answers.
/// `load` runs with no lock held.
pub(super) fn open(
    file: SettingsFile,
    load: impl Fn(&SettingsFile) -> Result<Loaded, SettingsError>,
) -> Result<Found, SettingsError> {
    let path = file.resolved_path();
    for _ in 0..MAX_OPEN_TRIES {
        let states_before = {
            let mut files = lock();
            remove_ended(&mut files);
            let opened = files.entry(path.clone()).or_default();
            if let Some(live) = opened.shared.upgrade() {
                return Ok(Found::Live(live));
            }
            opened.readers += 1;
            opened.states
        };
        let _reading = Reading(&path);
        let loaded = load(&file);

        let mut files = lock();
        let opened = files.entry(path.clone()).or_default();
        if let Some(live) = opened.shared.upgrade() {
            return Ok(Found::Live(live));
        }
        if opened.states != states_before {
            continue;
        }
        let shared = Arc::new(match loaded? {
            Loaded::Saved(entries) => Shared::saved(file, entries),
            Loaded::Unsaved => Shared::unsaved(file),
        });
        opened.shared = Arc::downgrade(&shared);
        opened.states += 1;
        return Ok(Found::New(shared));
    }
    Err(SettingsError::Io)
}
