use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

type Hook = Box<dyn FnOnce() + Send>;

/// The cancel of one pick, as its [`PickerSource`](super::PickerSource) and
/// [`PickedItem`](super::PickedItem) see it. Clones share it. `Debug` shows whether it is
/// cancelled.
#[derive(Clone)]
pub struct PickCancel {
    phase: Arc<Mutex<Phase>>,
}

enum Phase {
    Running(Option<Hook>),
    Cancelled,
    /// The pick ended uncancelled.
    Ended,
}

impl PickCancel {
    pub(crate) fn new() -> PickCancel {
        PickCancel {
            phase: Arc::new(Mutex::new(Phase::Running(None))),
        }
    }

    /// Whether the pick was cancelled, so that nobody waits for its file. Any thread may ask.
    pub fn is_cancelled(&self) -> bool {
        matches!(*self.lock(), Phase::Cancelled)
    }

    /// Runs `hook` once when the pick is cancelled, in place of any hook given before. When the
    /// pick is cancelled already, it runs at once on the calling thread. A hook whose pick ends
    /// uncancelled is dropped unrun.
    ///
    /// The cancel runs it on the host's `framebind-plugin-control` thread, which every half of the
    /// app shares. So it must only tell the source to end the pick, for example by signalling the
    /// wait of [`show`](super::PickerSource::show) or closing a file, and return. It must not wait
    /// for I/O, a dialog or another thread. It may run while the pick ends for another reason, or
    /// just after.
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

    /// Cancels a pick that runs, and runs its hook. Does nothing the second time, or once the pick
    /// ended.
    pub(crate) fn cancel(&self) {
        if let Some(hook) = self.leave_running(Phase::Cancelled) {
            hook();
        }
    }

    /// Ends the pick and drops its hook, unless a cancel took it.
    pub(crate) fn end(&self) {
        drop(self.leave_running(Phase::Ended));
    }

    /// Changes a running pick's phase to `next` and returns its hook, to run or drop with the lock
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
