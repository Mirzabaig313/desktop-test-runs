//! How many calls a half runs at once, and the table of the calls that run.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::MAX_HALF_THREADS;

use crate::ConfigError;

/// How many calls a half runs at once by default. With 2, one call that waits on a stalled DNS
/// lookup does not hold up the next one.
pub const DEFAULT_CONCURRENCY: usize = 2;

/// The most calls a half runs at once, which is the most the host runs for any half. Each running
/// call can hold a reply up to its body cap.
pub const MAX_CONCURRENCY: usize = 8;

const _: () = assert!(MAX_CONCURRENCY == MAX_HALF_THREADS);

/// Checks the concurrency an app gives a half.
///
/// # Errors
///
/// [`ConfigError::Concurrency`] outside 1 to [`MAX_CONCURRENCY`].
pub fn check_concurrency(concurrency: usize) -> Result<(), ConfigError> {
    if (1..=MAX_CONCURRENCY).contains(&concurrency) {
        Ok(())
    } else {
        Err(ConfigError::Concurrency)
    }
}

/// The calls a half runs, each with the state `T` that a cancel and the host's close need. An entry
/// lives while its call runs. No code of the half runs under the table's lock. `Debug` shows the
/// count.
pub struct RunningCalls<T> {
    calls: Mutex<Calls<T>>,
}

struct Calls<T> {
    closed: bool,
    running: HashMap<u64, Arc<T>>,
}

impl<T> RunningCalls<T> {
    /// Creates an empty table.
    pub fn new() -> RunningCalls<T> {
        RunningCalls {
            calls: Mutex::new(Calls {
                closed: false,
                running: HashMap::new(),
            }),
        }
    }

    /// Adds call `id` with its `state` until the returned entry drops. `None` once the host closed,
    /// and for an id that already runs.
    ///
    /// Read the call's own flag (`HalfCall::is_cancelled`) after this. A cancel that came before is
    /// seen there, and a later one finds the entry.
    pub fn register(&self, id: u64, state: &Arc<T>) -> Option<RunningCall<'_, T>> {
        let mut calls = self.lock();
        if calls.closed || calls.running.contains_key(&id) {
            return None;
        }
        calls.running.insert(id, Arc::clone(state));
        Some(RunningCall { table: self, id })
    }

    /// The state of call `id`, if it runs.
    pub fn get(&self, id: u64) -> Option<Arc<T>> {
        self.lock().running.get(&id).map(Arc::clone)
    }

    /// Closes the table, so that no later call registers. Returns the states of the calls that run,
    /// for the half to end.
    #[must_use = "the calls that run are ended by the half"]
    pub fn close(&self) -> Vec<Arc<T>> {
        let mut calls = self.lock();
        calls.closed = true;
        calls.running.values().map(Arc::clone).collect()
    }

    #[cfg(test)]
    pub(crate) fn calls_are_unlocked(&self) -> bool {
        self.calls.try_lock().is_ok()
    }

    /// A poisoned lock is taken over: each change under it is whole.
    fn lock(&self) -> MutexGuard<'_, Calls<T>> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T> Default for RunningCalls<T> {
    fn default() -> RunningCalls<T> {
        RunningCalls::new()
    }
}

impl<T> fmt::Debug for RunningCalls<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.lock().running.len(), f)
    }
}

/// A call's entry in [`RunningCalls`], removed when it drops.
#[must_use = "the entry is removed when it drops"]
pub struct RunningCall<'a, T> {
    table: &'a RunningCalls<T>,
    id: u64,
}

impl<T> Drop for RunningCall<'_, T> {
    fn drop(&mut self) {
        let removed = self.table.lock().running.remove(&self.id);
        // Outside the lock, as a state's drop is the half's code.
        drop(removed);
    }
}

impl<T> fmt::Debug for RunningCall<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunningCall")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}
