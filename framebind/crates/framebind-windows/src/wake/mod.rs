//! The wake hook's latch (`docs/host-contract.md` §3 step 8): any thread asks the UI thread for
//! one plugin delivery, and the event loop takes the request once.
//!
//! The app calls its wake hook at most once per delivery cycle, but a reply, an event and a
//! picture decode can each call it from their own threads. The latch makes every wake before the
//! loop takes it one signal: the first sets the flag and signals (one `SetEvent`); the rest find
//! the flag set and do nothing. The loop takes the flag before it delivers, so a wake during the
//! delivery signals again and is not lost. The same latch as the Linux host's.

use std::sync::atomic::{AtomicBool, Ordering};

/// One pending wake of the UI thread, and the signal that tells the event loop about it.
pub(crate) struct WakeLatch<S> {
    pending: AtomicBool,
    signal: S,
}

impl<S: Fn()> WakeLatch<S> {
    /// A latch with no wake pending, whose first wake calls `signal`.
    pub(crate) const fn new(signal: S) -> WakeLatch<S> {
        WakeLatch {
            pending: AtomicBool::new(false),
            signal,
        }
    }

    /// Asks for one delivery on the UI thread; any thread. Only the first wake since the loop
    /// last took one calls the signal. No heap operation.
    pub(crate) fn wake(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            (self.signal)();
        }
    }

    /// Whether a wake is pending, clearing it: the loop calls it before each delivery.
    pub(crate) fn take(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }
}

#[cfg(test)]
mod tests;
