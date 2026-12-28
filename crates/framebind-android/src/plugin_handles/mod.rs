//! The plugin bridges Kotlin holds, by handle.
//!
//! A handle is a number, never an address, and is never reused, so a stale or wrong `Long` from
//! Kotlin finds nothing. Plugin entries run on several threads, so the table is process-wide behind
//! a `Mutex`. A lookup clones the `Arc`, so a release leaves a running call its value. Values are
//! always dropped after the lock is released.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Kotlin takes one per host, and a process holds at most `handles::MAX_LIVE_HOSTS` (8) hosts.
pub const MAX_PLUGIN_BRIDGES: usize = 8;

/// Each live handle with its value.
pub struct BridgeHandles<T> {
    table: Mutex<Table<T>>,
}

struct Table<T> {
    slots: [Option<(i64, Arc<T>)>; MAX_PLUGIN_BRIDGES],
    next: i64,
}

impl<T> BridgeHandles<T> {
    pub const fn new() -> Self {
        BridgeHandles {
            table: Mutex::new(Table {
                slots: [const { None }; MAX_PLUGIN_BRIDGES],
                next: 1,
            }),
        }
    }

    /// Recovers a poisoned lock: only slot moves and `Arc` clones run under it, so a panic cannot
    /// leave the table half changed.
    fn lock(&self) -> MutexGuard<'_, Table<T>> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns the new handle, never 0. `None` when the table is full or every handle was issued.
    pub fn register(&self, value: Arc<T>) -> Option<i64> {
        let mut table = self.lock();
        let free = table.slots.iter().position(Option::is_none);
        let after = table.next.checked_add(1);
        let (Some(free), Some(after)) = (free, after) else {
            drop(table);
            drop(value);
            return None;
        };
        let handle = table.next;
        table.next = after;
        table.slots[free] = Some((handle, value));
        Some(handle)
    }

    /// `None` for 0, an unknown handle or a released one.
    pub fn lookup(&self, handle: i64) -> Option<Arc<T>> {
        let table = self.lock();
        table
            .slots
            .iter()
            .flatten()
            .find(|(h, _)| *h == handle)
            .map(|(_, v)| Arc::clone(v))
    }

    /// False when `handle` is unknown or already released.
    pub fn release(&self, handle: i64) -> bool {
        let taken = {
            let mut table = self.lock();
            table
                .slots
                .iter_mut()
                .find(|slot| slot.as_ref().is_some_and(|(h, _)| *h == handle))
                .and_then(Option::take)
        };
        taken.is_some()
    }

    #[cfg(test)]
    fn lock_is_free(&self) -> bool {
        self.table.try_lock().is_ok()
    }
}

#[cfg(test)]
mod tests;
