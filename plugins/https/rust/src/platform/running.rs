//! How many calls a half runs at once, and the table of the calls that run, which a cancel and the
//! host's close reach.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::MAX_HALF_THREADS;

use crate::ConfigError;

/// How many calls a half runs at once when the app names no other number: 2, so one call that
/// waits on a stalled DNS lookup holds no later call while the other runs. Kotlin twin
/// `HttpsPlugin.DEFAULT_CONCURRENCY`.
pub const DEFAULT_CONCURRENCY: usize = 2;

/// The most calls a half runs at once, which is the most the host runs for any half
/// (`framebind_core::plugin::MAX_HALF_THREADS`). Each running call holds a reply up to its body
/// cap, so this times the body cap bounds the replies held at once. Kotlin twin
/// `HttpsPlugin.MAX_CONCURRENCY`.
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

/// The calls a half runs, by call id, each with the state `T` that a cancel and the host's close
/// reach. An entry lives while its call runs, so the host's pool bounds the table. One lock guards
/// it, and no code of the half runs under that lock. `Debug` shows the count.
pub struct RunningCalls<T> {
    calls: Mutex<Calls<T>>,
}

struct Calls<T> {
    closed: bool,
    running: HashMap<u64, Arc<T>>,
}

impl<T> RunningCalls<T> {
    /// A table with no call.
    pub fn new() -> RunningCalls<T> {
        RunningCalls {
            calls: Mutex::new(Calls {
                closed: false,
                running: HashMap::new(),
            }),
        }
    }

    /// The entry of call `id`, whose state is `state`, until the entry drops; `None` once the
    /// host closed, and for an id that already runs, whose entry stays (a host gives each call an
    /// id of its own). The half reads the call's own flag (`HalfCall::is_cancelled`) after this: a
    /// cancel that came before is seen there, and a later one finds the entry.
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

    /// The host closed: no later call registers. The states of the calls that run, for the half
    /// to end.
    #[must_use = "the calls that run are ended by the half"]
    pub fn close(&self) -> Vec<Arc<T>> {
        let mut calls = self.lock();
        calls.closed = true;
        calls.running.values().map(Arc::clone).collect()
    }

    /// Whether no thread holds the lock.
    #[cfg(test)]
    pub(crate) fn calls_are_unlocked(&self) -> bool {
        self.calls.try_lock().is_ok()
    }

    /// Locks the table. A poisoned lock is recovered: each change under it is whole.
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

/// A call's entry in [`RunningCalls`], removed when it drops, on unwind too.
#[must_use = "the entry is removed when it drops"]
pub struct RunningCall<'a, T> {
    table: &'a RunningCalls<T>,
    id: u64,
}

impl<T> Drop for RunningCall<'_, T> {
    fn drop(&mut self) {
        let removed = self.table.lock().running.remove(&self.id);
        // With the lock let go: a state's drop is the half's code.
        drop(removed);
    }
}

/// The call's id.
impl<T> fmt::Debug for RunningCall<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunningCall")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}
