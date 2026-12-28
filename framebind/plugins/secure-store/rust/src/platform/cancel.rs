use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

type Hook = Box<dyn FnOnce() + Send>;

/// The cancel of one [`unlock`](super::SecretKeeper::unlock). A clone is of the same `unlock`.
#[derive(Clone)]
pub struct UnlockCancel {
    phase: Arc<Mutex<Phase>>,
}

enum Phase {
    Running(Option<Hook>),
    Cancelled,
    Ended,
}

impl UnlockCancel {
    pub(super) fn new() -> UnlockCancel {
        UnlockCancel {
            phase: Arc::new(Mutex::new(Phase::Running(None))),
        }
    }

    /// Whether the `unlock` was cancelled, so nobody waits for it.
    pub fn is_cancelled(&self) -> bool {
        matches!(*self.lock(), Phase::Cancelled)
    }

    /// Runs `hook` once when the `unlock` is cancelled, or at once on the calling thread when it is
    /// cancelled already. It replaces a hook given before. A hook whose `unlock` ends uncancelled
    /// is dropped unrun.
    ///
    /// The hook runs on the host's `framebind-plugin-control` thread, which every half of the app
    /// shares, so it must not wait: it only tells the keeper to end. It may run while the `unlock`
    /// ends for another reason, or just after.
    pub fn on_cancel(&self, hook: impl FnOnce() + Send + 'static) {
        let hook: Hook = Box::new(hook);
        let mut phase = self.lock();
        let (replaced, late) = match &mut *phase {
            Phase::Running(current) => (current.replace(hook), None),
            Phase::Cancelled => (None, Some(hook)),
            Phase::Ended => (Some(hook), None),
        };
        drop(phase);
        // The hook is the keeper's code, so it runs and drops with the lock free.
        drop(replaced);
        if let Some(late) = late {
            late();
        }
    }

    /// Does nothing the second time, and once the `unlock` ended.
    pub(super) fn cancel(&self) {
        if let Some(hook) = self.leave_running(Phase::Cancelled) {
            hook();
        }
    }

    /// The hook drops, unless a cancel took it.
    pub(super) fn end(&self) {
        drop(self.leave_running(Phase::Ended));
    }

    /// Gives the hook of a running `unlock`, to run or drop with the lock free.
    fn leave_running(&self, next: Phase) -> Option<Hook> {
        let mut phase = self.lock();
        let Phase::Running(hook) = &mut *phase else {
            return None;
        };
        let hook = hook.take();
        *phase = next;
        hook
    }

    /// A poisoned lock is taken over: no hook runs under it, so the phase is whole.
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
