//! Turns several wakes from any thread into one signal for the event loop.
//!
//! The loop takes the flag before it delivers, so a wake during a delivery signals again.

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

    /// Asks for a delivery, from any thread. Only the first wake since the last [`WakeLatch::take`]
    /// signals.
    pub(crate) fn wake(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            (self.signal)();
        }
    }

    /// Takes a pending wake. The loop calls it before each delivery.
    pub(crate) fn take(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }
}

#[cfg(test)]
mod tests;
