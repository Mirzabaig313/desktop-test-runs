//! What a keeper learns of its `unlock`'s cancel: a flag to read, and a hook to be told by.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// What a keeper gave to be told of the cancel.
type Hook = Box<dyn FnOnce() + Send>;

/// The cancel of one [`unlock`](super::SecretKeeper::unlock). `Clone`, `Send` and `Sync`: a clone
/// is of the same `unlock`.
///
/// Its lock is never held while a hook runs or drops, and never together with the engine's.
#[derive(Clone)]
pub struct UnlockCancel {
    phase: Arc<Mutex<Phase>>,
}

enum Phase {
    Running(Option<Hook>),
    Cancelled,
    /// The `unlock` ended uncancelled: nothing is left to tell.
    Ended,
}

impl UnlockCancel {
    /// Of an `unlock` that runs.
    pub(super) fn new() -> UnlockCancel {
        UnlockCancel {
            phase: Arc::new(Mutex::new(Phase::Running(None))),
        }
    }

    /// Whether the `unlock` was cancelled: nobody waits for it. Any thread.
    pub fn is_cancelled(&self) -> bool {
        matches!(*self.lock(), Phase::Cancelled)
    }

    /// Has `hook` run once when the `unlock` is cancelled, in place of any hook given before; at
    /// once, on the calling thread, when it is cancelled already. A hook whose `unlock` ends
    /// uncancelled is dropped unrun.
    ///
    /// The cancel runs it on the host's `framebind-plugin-control` thread, which every half of the
    /// app shares. So it only tells the keeper to end (it signals the wait, or sends the system's
    /// window its dismissal) and returns: it waits for nothing. No lock of the engine's is held
    /// while it runs. It may run while the `unlock` ends for another reason, or just after.
    pub fn on_cancel(&self, hook: impl FnOnce() + Send + 'static) {
        let hook: Hook = Box::new(hook);
        let mut phase = self.lock();
        let (replaced, late) = match &mut *phase {
            Phase::Running(current) => (current.replace(hook), None),
            Phase::Cancelled => (None, Some(hook)),
            Phase::Ended => (Some(hook), None),
        };
        drop(phase);
        // The keeper's code runs and drops here, with the lock free.
        drop(replaced);
        if let Some(late) = late {
            late();
        }
    }

    /// Cancels an `unlock` that runs, and runs its hook. The second time, and once the `unlock`
    /// ended, it does nothing.
    pub(super) fn cancel(&self) {
        if let Some(hook) = self.leave_running(Phase::Cancelled) {
            hook();
        }
    }

    /// The `unlock` ended: its hook drops, unless a cancel took it.
    pub(super) fn end(&self) {
        drop(self.leave_running(Phase::Ended));
    }

    /// Changes a running `unlock`'s phase to `next` and gives its hook, to run or drop with the
    /// lock free.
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

impl fmt::Debug for UnlockCancel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnlockCancel")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}
