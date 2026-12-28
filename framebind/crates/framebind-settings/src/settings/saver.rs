//! The state shared by the handles of one settings file, and the thread that saves it.
//!
//! Only the saver writes the file, without holding the lock. It decides to end under the same lock
//! that a change takes, so a change either reaches the running saver or starts a new one.

use std::io;
use std::mem;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use crate::SettingsError;
use crate::folder::SettingsFile;
use crate::format::{Entries, Value};

const SAVER_THREAD: &str = "framebind-settings";

/// How often a failed save is tried again before its changes wait for the next change or flush.
const MAX_SAVE_RETRIES: usize = 2;

const RETRY_DELAYS_MS: [u32; MAX_SAVE_RETRIES] = [100, 500];

pub(super) struct Shared {
    pub(super) file: SettingsFile,
    state: Mutex<State>,
    /// Notified after every write and when the saver ends.
    saver_moved: Condvar,
    #[cfg(test)]
    pub(super) seams: Seams,
}

struct State {
    entries: Entries,
    /// How many changes were made.
    changes: u64,
    /// The value of `changes` that is in the file.
    saved: u64,
    /// A saver runs or is starting, and will see the newest `changes`.
    saver_runs: bool,
    last_error: Option<SettingsError>,
}

#[cfg(test)]
type Pause = Box<dyn Fn(Duration) + Send>;

/// Hooks for the tests.
#[cfg(test)]
#[derive(Default)]
pub(super) struct Seams {
    /// The savers that were started, to join.
    pub(super) savers: Mutex<Vec<thread::JoinHandle<()>>>,
    /// Makes every thread start fail.
    pub(super) refuse_threads: std::sync::atomic::AtomicBool,
    /// Runs instead of the wait before the next try.
    pub(super) on_pause: Mutex<Option<Pause>>,
    /// Told of each flush that is about to wait, with the state's lock held.
    pub(super) flush_waits: Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

/// Marks the saver as ended when it unwinds. A normal end forgets this guard.
struct SaverUnwinds<'a>(&'a Shared);

impl Drop for SaverUnwinds<'_> {
    fn drop(&mut self) {
        self.0.lock().saver_runs = false;
        self.0.saver_moved.notify_all();
    }
}

impl Shared {
    pub(super) fn saved(file: SettingsFile, entries: Entries) -> Shared {
        Shared::with_changes(file, entries, 0)
    }

    /// Empty settings over a file that may hold some, so there is a change to save.
    pub(super) fn unsaved(file: SettingsFile) -> Shared {
        Shared::with_changes(file, Entries::default(), 1)
    }

    fn with_changes(file: SettingsFile, entries: Entries, changes: u64) -> Shared {
        Shared {
            file,
            state: Mutex::new(State {
                entries,
                changes,
                saved: 0,
                saver_runs: false,
                last_error: None,
            }),
            saver_moved: Condvar::new(),
            #[cfg(test)]
            seams: Seams::default(),
        }
    }

    /// Only this crate's code runs under the lock and it changes the state in single steps, so a
    /// poisoned lock is used as it is.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn value<T>(&self, key: &str, read: fn(&Value) -> Option<T>) -> Option<T> {
        self.lock().entries.get(key).and_then(read)
    }

    pub(super) fn last_error(&self) -> Option<SettingsError> {
        self.lock().last_error
    }

    /// The number of settings and of unsaved changes.
    pub(super) fn counts(&self) -> (usize, u64) {
        let state = self.lock();
        (state.entries.len(), state.changes - state.saved)
    }

    /// Runs `change`, which returns whether it changed anything, and starts a saver if needed.
    /// Never waits for the disk.
    pub(super) fn change(
        self: &Arc<Shared>,
        change: impl FnOnce(&mut Entries) -> Result<bool, SettingsError>,
    ) -> Result<(), SettingsError> {
        let mut state = self.lock();
        if change(&mut state.entries)? {
            state.changes += 1;
            self.see_that_a_saver_runs(state);
        }
        Ok(())
    }

    /// Waits until the changes made before the call are saved or given up. Not for the UI thread.
    pub(super) fn flush(self: &Arc<Shared>) -> Result<(), SettingsError> {
        let state = self.lock();
        let wanted = state.changes;
        if state.saved >= wanted {
            return Ok(());
        }
        self.see_that_a_saver_runs(state);
        let state = self.lock();
        #[cfg(test)]
        if let Some(hears) = &*self.seams.flush_waits.lock().expect("no panic") {
            let _ = hears.send(());
        }
        let state = self
            .saver_moved
            .wait_while(state, |state| state.saved < wanted && state.saver_runs)
            .unwrap_or_else(PoisonError::into_inner);
        if state.saved >= wanted {
            return Ok(());
        }
        // A saver that panicked leaves no error of its own.
        Err(state.last_error.unwrap_or(SettingsError::Io))
    }

    /// Starts a saver when none runs. If the system gives no thread, the changes wait for the next
    /// change or flush.
    fn see_that_a_saver_runs(self: &Arc<Shared>, mut state: MutexGuard<'_, State>) {
        if mem::replace(&mut state.saver_runs, true) {
            return;
        }
        drop(state);
        let shared = Arc::clone(self);
        if self.spawn(move || shared.save_until_saved()).is_err() {
            let mut state = self.lock();
            state.saver_runs = false;
            state.last_error = Some(SettingsError::Io);
            self.saver_moved.notify_all();
        }
    }

    fn spawn(&self, run: impl FnOnce() + Send + 'static) -> io::Result<()> {
        #[cfg(test)]
        if self
            .seams
            .refuse_threads
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Err(io::Error::other("a test refuses the thread"));
        }
        let saver = thread::Builder::new()
            .name(SAVER_THREAD.into())
            .spawn(run)?;
        #[cfg(test)]
        self.seams.savers.lock().expect("no panic").push(saver);
        // The thread ends by itself.
        #[cfg(not(test))]
        drop(saver);
        Ok(())
    }

    /// Writes until the last change is saved or has failed at every try. Each try writes the newest
    /// settings. A change made during the last try gets tries of its own.
    fn save_until_saved(&self) {
        let unwinds = SaverUnwinds(self);
        let mut retries = 0;
        let mut state = self.lock();
        while state.saved != state.changes {
            let tried = state.changes;
            let result;
            (state, result) = self.write(state);
            if result.is_ok() {
                retries = 0;
            } else if let Some(delay_ms) = RETRY_DELAYS_MS.get(retries) {
                retries += 1;
                drop(state);
                self.pause(Duration::from_millis(u64::from(*delay_ms)));
                state = self.lock();
            } else if state.changes == tried {
                break;
            } else {
                retries = 0;
            }
        }
        state.saver_runs = false;
        drop(state);
        self.saver_moved.notify_all();
        mem::forget(unwinds);
    }

    fn pause(&self, delay: Duration) {
        #[cfg(test)]
        if let Some(on_pause) = &*self.seams.on_pause.lock().expect("no panic") {
            return on_pause(delay);
        }
        thread::sleep(delay);
    }

    /// Writes the current settings, without the lock during the write.
    fn write<'a>(
        &'a self,
        state: MutexGuard<'a, State>,
    ) -> (MutexGuard<'a, State>, Result<(), SettingsError>) {
        let bytes = state.entries.encode();
        let written = state.changes;
        drop(state);
        let result = self.file.replace(&bytes);
        let mut state = self.lock();
        state.last_error = result.err();
        if result.is_ok() {
            state.saved = written;
        }
        self.saver_moved.notify_all();
        (state, result)
    }
}
