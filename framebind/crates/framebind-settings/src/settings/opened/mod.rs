//! The settings files open in this process, so that every open of a file shares one state.
//!
//! The map holds each state weakly: it lives as long as a handle or its saver. The lock is never
//! held during file work or together with a state's own lock.
//!
//! Two opens can read the same file at once. The first to finish makes the state and the other
//! takes it. If that state was saved and dropped in the meantime, the other's read may be old, so
//! it reads again.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use super::saver::Shared;
use crate::SettingsError;
use crate::folder::SettingsFile;
use crate::format::Entries;

/// How often one open reads its file. It reads again only when another open made and dropped a
/// state during the read.
const MAX_OPEN_TRIES: usize = 8;

static OPENED: Mutex<BTreeMap<PathBuf, Opened>> = Mutex::new(BTreeMap::new());

/// Kept while the state lives or an open reads the file.
#[derive(Default)]
struct Opened {
    shared: Weak<Shared>,
    /// How many states this entry has had.
    states: u64,
    /// How many opens are reading the file.
    readers: usize,
}

/// A panic under the lock leaves the map whole, so a poisoned lock is used as it is.
fn lock() -> MutexGuard<'static, BTreeMap<PathBuf, Opened>> {
    OPENED.lock().unwrap_or_else(PoisonError::into_inner)
}

fn remove_ended(files: &mut BTreeMap<PathBuf, Opened>) {
    files.retain(|_, opened| opened.readers > 0 || opened.shared.strong_count() > 0);
}

/// Counts as a reader of the file at the path until it drops, also when the open unwinds.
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

pub(super) enum Found {
    /// The file was already open.
    Live(Arc<Shared>),
    /// This open made the state.
    New(Arc<Shared>),
}

pub(super) enum Loaded {
    Saved(Entries),
    /// No settings, over a file that may hold some.
    Unsaved,
}

/// The state of `file` in this process, or a new one from what `load` returns. `load` runs without
/// the lock.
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
