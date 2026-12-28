//! A latch that turns many wakes from any thread into one signal to the event loop.
//!
//! The loop clears the latch before it delivers, so a wake during a delivery signals again.

use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) struct WakeLatch<S> {
    pending: AtomicBool,
    signal: S,
}

impl<S: Fn()> WakeLatch<S> {
    pub(crate) const fn new(signal: S) -> WakeLatch<S> {
        WakeLatch {
            pending: AtomicBool::new(false),
            signal,
        }
    }

    /// Signals the loop unless a wake is already pending. Any thread. Does not allocate.
    pub(crate) fn wake(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            (self.signal)();
        }
    }

    /// Clears a pending wake and returns whether there was one. Call it before each delivery.
    pub(crate) fn take(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }
}

#[cfg(test)]
mod tests;
