//! The hosts the platform shell holds, by handle: what the create entry hands out (Android's
//! `nativeCreate` as a `Long`, the Apple shell's `framebind_host_create` as an `int64_t`) and
//! every other entry passes back (O-I7).
//!
//! A handle is a number, never the host's address. The table that maps it to the host lives on
//! the thread that created the host (the UI thread: Android's, or the Apple shell's main
//! thread), so a handle that comes back on another thread finds nothing there, and a handle
//! whose host was destroyed finds nothing anywhere: a stale or foreign number from the shell is
//! refused instead of being read as a pointer. Handles are never reused, so one whose host is
//! gone never names a later host made at the same address. Handle 0 is never issued: to the
//! shell it means "no host".
//!
//! A lookup marks its host in use until its guard ([`InUse`]) drops: while one entry holds the
//! host, a nested entry for the same handle (an Android accessibility export that calls into
//! Java, which calls back) finds nothing, so no second `&mut` to the host exists, and a destroy
//! frees nothing, so the host is never freed under a live borrow. A call during the thread's
//! teardown, once the table is gone, finds nothing too.
//!
//! Registering a host pushes to the table once (one heap operation per create); a lookup, made
//! by every entry and every frame, touches no heap.

use std::cell::{Cell, RefCell};

/// One live host: its handle, its address, and whether an [`InUse`] holds it.
struct Entry {
    handle: i64,
    host: *mut (),
    in_use: bool,
}

/// The most hosts one thread holds at once ([`register`] refuses another). An activity holds
/// one; a recreation holds the old one only until its `onDestroy`.
pub const MAX_LIVE_HOSTS: usize = 8;

thread_local! {
    /// The live hosts of this thread: each handle with its host's address and whether an
    /// entry holds it now.
    static LIVE: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
    /// The handle the next host gets on this thread.
    static NEXT: Cell<i64> = const { Cell::new(1) };
}

/// Records `host` and returns its new handle, never 0; `None` when this thread already holds
/// [`MAX_LIVE_HOSTS`] hosts or has issued every handle (the caller then frees `host`).
///
/// # Safety
/// Once this returns a handle, `host` stays live, and is freed only after [`release`] returns
/// it: every [`lookup`] until then hands it out. While a [`lookup`] guard holds it, nothing
/// reads or writes it except through that guard. The table keeps no type, and a platform's
/// exports read every host of their thread's table as one type (Android's `AppRef` as its
/// `App`, the Apple exports as their `AppleHost`): on a thread where a platform's exports run,
/// every host registered is a `Box::into_raw` of that type (`hand_out` in each). Only a thread
/// that runs no such export (a test) may register an address of another type.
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

/// A host held by one entry: found by [`lookup`], marked in use until this drops.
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
        // During the thread's teardown the table is gone, and so is the mark.
        let _ = LIVE.try_with(|live| {
            if let Ok(mut live) = live.try_borrow_mut()
                && let Some(e) = live.iter_mut().find(|e| e.handle == self.handle)
            {
                e.in_use = false;
            }
        });
    }
}

/// The host `handle` names on this thread, marked in use until the guard drops; `None` for 0,
/// an unknown handle, a released one, one made on another thread, one an entry holds now, or
/// a call during the thread's teardown.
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

/// Whether an entry on this thread holds the host `handle` names now (so [`release`] refuses
/// it); false for an unknown handle and during the thread's teardown.
pub fn is_in_use(handle: i64) -> bool {
    LIVE.try_with(|live| {
        live.try_borrow()
            .is_ok_and(|live| live.iter().any(|e| e.handle == handle && e.in_use))
    })
    .unwrap_or(false)
}

/// Forgets `handle` and returns its host, for the caller to free; `None` when [`lookup`] finds
/// nothing (so a second destroy frees nothing), and while an entry holds the host.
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
