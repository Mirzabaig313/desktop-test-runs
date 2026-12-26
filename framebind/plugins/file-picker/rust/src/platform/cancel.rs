//! What a source learns of its pick's cancel: a flag to read, and a hook to be told by.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// What a source gave to be told of the cancel.
type Hook = Box<dyn FnOnce() + Send>;

/// The cancel of one pick, as its [`PickerSource`](super::PickerSource) and
/// [`PickedItem`](super::PickedItem) see it. `Clone`, `Send` and `Sync`: a clone is of the same
/// pick.
///
/// Its lock is never held while a hook runs or drops, and never together with the engine's.
/// `Debug` shows whether it is cancelled.
#[derive(Clone)]
pub struct PickCancel {
    phase: Arc<Mutex<Phase>>,
}

enum Phase {
    Running(Option<Hook>),
    Cancelled,
    /// The pick ended uncancelled: nothing is left to tell.
    Ended,
}

impl PickCancel {
    /// Of a pick that runs.
    pub(crate) fn new() -> PickCancel {
        PickCancel {
            phase: Arc::new(Mutex::new(Phase::Running(None))),
        }
    }

    /// Whether the pick was cancelled: nobody waits for its file. Any thread.
    pub fn is_cancelled(&self) -> bool {
        matches!(*self.lock(), Phase::Cancelled)
    }

    /// Has `hook` run once when the pick is cancelled, in place of any hook given before; at once,
    /// on the calling thread, when it is cancelled already. A hook whose pick ends uncancelled is
    /// dropped unrun.
    ///
    /// The cancel runs it on the host's `framebind-plugin-control` thread, which every half of the
    /// app shares. So it only tells the source to end the pick (it signals the wait of `show`,
    /// queues a block that dismisses the picker, closes a file) and returns: it waits for no
    /// I/O, no dialog and no other thread's work. The thread of
    /// [`show`](super::PickerSource::show) does the waiting. No lock of the engine's is held while
    /// it runs. It may run while the pick ends for another reason, or just after.
    pub fn on_cancel(&self, hook: impl FnOnce() + Send + 'static) {
        let hook: Hook = Box::new(hook);
        let mut phase = self.lock();
        let (replaced, late) = match &mut *phase {
            Phase::Running(current) => (current.replace(hook), None),
            Phase::Cancelled => (None, Some(hook)),
            Phase::Ended => (Some(hook), None),
        };
        drop(phase);
        // The source's code runs and drops here, with the lock free.
        drop(replaced);
        if let Some(late) = late {
            late();
        }
    }

    /// Cancels a pick that runs, and runs its hook; does nothing the second time, or once the
    /// pick ended.
    pub(crate) fn cancel(&self) {
        if let Some(hook) = self.leave_running(Phase::Cancelled) {
            hook();
        }
    }

    /// The pick ended: its hook drops, unless a cancel took it.
    pub(crate) fn end(&self) {
        drop(self.leave_running(Phase::Ended));
    }

    /// Changes a running pick's phase to `next` and gives its hook, to run or drop with the lock
    /// free.
    fn leave_running(&self, next: Phase) -> Option<Hook> {
        let mut phase = self.lock();
        let Phase::Running(hook) = &mut *phase else {
            return None;
        };
        let hook = hook.take();
        *phase = next;
        hook
    }

    /// A poisoned lock is taken over: no hook runs or drops under it, so the phase is whole.
    fn lock(&self) -> MutexGuard<'_, Phase> {
        self.phase.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for PickCancel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PickCancel")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}
