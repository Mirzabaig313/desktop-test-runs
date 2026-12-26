//! The plugin bridges Kotlin holds, by handle: what `nativePluginBridge` hands out as a `Long`
//! and the other plugin entries pass back.
//!
//! A handle is a number, never an address: a stale, wrong or released `Long` from Kotlin finds
//! nothing and is refused, and a second release frees nothing. The plugin entries run on the
//! pump thread, the plugin threads and the main thread, so the table is one process-wide
//! `Mutex`, not the UI thread's host table (`handles`). Each entry clones its value under the
//! lock and uses the clone after the guard is gone, so a release during a running call (the
//! pump's wait) leaves that call its value. Handles are never reused, and 0 is never issued.
//!
//! No heap: the table is a fixed array, a lookup clones an `Arc`, and a value leaves the table
//! (a release, or a refused register) to be dropped after the guard (guideline 49).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The most plugin bridges held at once ([`BridgeHandles::register`] refuses another). Kotlin
/// takes one per host, and a process holds at most `handles::MAX_LIVE_HOSTS` (8) hosts.
pub const MAX_PLUGIN_BRIDGES: usize = 8;

/// The table: each live handle with its value.
pub struct BridgeHandles<T> {
    table: Mutex<Table<T>>,
}

struct Table<T> {
    slots: [Option<(i64, Arc<T>)>; MAX_PLUGIN_BRIDGES],
    /// The handle the next register gets.
    next: i64,
}

impl<T> BridgeHandles<T> {
    /// An empty table, for a `static`.
    pub const fn new() -> Self {
        BridgeHandles {
            table: Mutex::new(Table {
                slots: [const { None }; MAX_PLUGIN_BRIDGES],
                next: 1,
            }),
        }
    }

    /// The table, a poisoned lock recovered: no user code runs under it (only slot moves and
    /// `Arc` clones), so a panic cannot leave it half changed.
    fn lock(&self) -> MutexGuard<'_, Table<T>> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records `value` and returns its new handle, never 0; `None` when the table holds
    /// [`MAX_PLUGIN_BRIDGES`] values or every handle was issued. A refused `value` is dropped
    /// after the guard.
    pub fn register(&self, value: Arc<T>) -> Option<i64> {
        let mut table = self.lock();
        let Some(free) = table.slots.iter().position(Option::is_none) else {
            drop(table);
            drop(value);
            return None;
        };
        let Some(after) = table.next.checked_add(1) else {
            drop(table);
            drop(value);
            return None;
        };
        let handle = table.next;
        table.next = after;
        table.slots[free] = Some((handle, value));
        Some(handle)
    }

    /// A clone of the value `handle` names; `None` for 0, an unknown handle or a released one.
    pub fn lookup(&self, handle: i64) -> Option<Arc<T>> {
        let table = self.lock();
        table
            .slots
            .iter()
            .flatten()
            .find(|(h, _)| *h == handle)
            .map(|(_, v)| Arc::clone(v))
    }

    /// Forgets `handle`; false when [`BridgeHandles::lookup`] finds nothing, so a second release
    /// frees nothing. The table's reference is dropped after the guard.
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

    /// Whether the lock is free now, for the tests of where values drop.
    #[cfg(test)]
    fn lock_is_free(&self) -> bool {
        self.table.try_lock().is_ok()
    }
}

#[cfg(test)]
mod tests;
