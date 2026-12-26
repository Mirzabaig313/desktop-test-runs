//! Who closes a request's handle. Two can: the pool thread that made it, when it is done with the
//! request, and WinHTTP's report of a write that must not go out, inside that report. The first to
//! ask closes it, once.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Open,
    /// Someone's close runs.
    Closing,
    Closed,
}

/// The state of one handle's close.
#[derive(Default)]
pub(crate) struct Closing {
    stage: Mutex<Stage>,
    changed: Condvar,
}

impl Closing {
    /// Whether the caller is the one who closes the handle: the first who asks. It says
    /// [`end`](Self::end) when the handle is closed.
    pub(crate) fn begin(&self) -> bool {
        let mut stage = self.lock();
        let is_first = *stage == Stage::Open;
        if is_first {
            *stage = Stage::Closing;
        }
        is_first
    }

    /// The handle is closed.
    pub(crate) fn end(&self) {
        *self.lock() = Stage::Closed;
        self.changed.notify_all();
    }

    /// Waits until the close that someone else began is over, so that the caller can close the
    /// handle's parent.
    pub(crate) fn wait(&self) {
        let stage = self.lock();
        let _closed = self
            .changed
            .wait_while(stage, |stage| *stage == Stage::Closing)
            .unwrap_or_else(PoisonError::into_inner);
    }

    /// Locks the stage. A poisoned lock is recovered: each change under it is whole.
    fn lock(&self) -> MutexGuard<'_, Stage> {
        self.stage.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
