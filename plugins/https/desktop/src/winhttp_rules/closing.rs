//! Who closes a request's handle: the pool thread that made it, or WinHTTP's report of a write that
//! must not go out. The first to ask closes it, once.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Open,
    Closing,
    Closed,
}

#[derive(Default)]
pub(crate) struct Closing {
    stage: Mutex<Stage>,
    changed: Condvar,
}

impl Closing {
    /// Whether the caller closes the handle, as the first who asks. It has to call
    /// [`end`](Self::end) once the handle is closed.
    pub(crate) fn begin(&self) -> bool {
        let mut stage = self.lock();
        let is_first = *stage == Stage::Open;
        if is_first {
            *stage = Stage::Closing;
        }
        is_first
    }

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

    /// A poisoned lock is taken over: each change under it is whole.
    fn lock(&self) -> MutexGuard<'_, Stage> {
        self.stage.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
