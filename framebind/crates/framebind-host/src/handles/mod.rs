//! Maps the handles that a platform shell holds to its hosts.
//!
//! A handle is a number, never an address. The table is local to the thread that created the host,
//! so a handle that is stale or used on another thread finds nothing. Handles are never reused, and
//! 0 is never issued.
//!
//! [`lookup`] marks a host as in use until its guard drops. A nested entry for the same handle then
//! finds nothing, so there is never a second `&mut` to the host and it is never freed while
//! borrowed.

use std::cell::{Cell, RefCell};

struct Entry {
    handle: i64,
    host: *mut (),
    in_use: bool,
}

/// The most hosts one thread can hold. An activity has one, and two for a moment while it is
/// recreated.
pub const MAX_LIVE_HOSTS: usize = 8;

thread_local! {
    static LIVE: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<i64> = const { Cell::new(1) };
}

/// Stores `host` and returns its handle. `None` if the thread already holds [`MAX_LIVE_HOSTS`] or
/// has used up its handles. The caller then frees `host`.
///
/// # Safety
///
/// `host` must stay valid until [`release`] returns it, and may only be accessed through a
/// [`lookup`] guard while one exists. A platform's entry points cast every host of their thread to
/// one type, so on such a thread `host` must be a `Box::into_raw` of that type.
pub unsafe fn register(host: *mut ()) -> Option<i64> {
    LIVE.try_with(|live| {
        let mut live = live.try_borrow_mut().ok()?;
        if live.len() >= MAX_LIVE_HOSTS {
            return None;
        }
        let handle = NEXT.try_with(Cell::get).ok()?;
        let after = handle.checked_add(1)?;
        NEXT.try_with(|next| next.set(after)).ok()?;
        live.push(Entry {
            handle,
            host,
            in_use: false,
        });
        Some(handle)
    })
    .ok()
    .flatten()
}

/// A host in use. The mark is removed on drop.
pub struct InUse {
    handle: i64,
    host: *mut (),
}

impl InUse {
    /// The host's address.
    pub fn host(&self) -> *mut () {
        self.host
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        // Fails while the thread is ending, when the table is gone too.
        let _ = LIVE.try_with(|live| {
            if let Ok(mut live) = live.try_borrow_mut()
                && let Some(e) = live.iter_mut().find(|e| e.handle == self.handle)
            {
                e.in_use = false;
            }
        });
    }
}

/// Finds the host of `handle` and marks it as in use. `None` for an unknown or released handle, one
/// of another thread, and one that is in use.
pub fn lookup(handle: i64) -> Option<InUse> {
    LIVE.try_with(|live| {
        let mut live = live.try_borrow_mut().ok()?;
        let e = live.iter_mut().find(|e| e.handle == handle && !e.in_use)?;
        e.in_use = true;
        Some(InUse {
            handle,
            host: e.host,
        })
    })
    .ok()
    .flatten()
}

/// Whether the host of `handle` is in use, so that [`release`] would refuse it.
pub fn is_in_use(handle: i64) -> bool {
    LIVE.try_with(|live| {
        live.try_borrow()
            .is_ok_and(|live| live.iter().any(|e| e.handle == handle && e.in_use))
    })
    .unwrap_or(false)
}

/// Removes `handle` and returns its host for the caller to free. `None` if it is unknown or in use.
pub fn release(handle: i64) -> Option<*mut ()> {
    LIVE.try_with(|live| {
        let mut live = live.try_borrow_mut().ok()?;
        let at = live.iter().position(|e| e.handle == handle && !e.in_use)?;
        Some(live.swap_remove(at).host)
    })
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests;
