//! Where a fake system stops: a test lets its keeper go on to the call it wants and holds it there.

use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::platform::turns::Place;
use crate::platform::{SecretKeeper, SecureStoreEngine};

/// How long a wait of the checks lasts before it fails: a hang guard, since each ends by the event
/// it waits for. A step that is held goes on after three times as long.
pub(super) const HANG_GUARD: Duration = Duration::from_secs(10);

/// What a [`FakeSystem`](super::FakeSystem) and the checks share: the steps of its keeper, and
/// where its engines take turns, apart from every other test's.
///
/// For the tests of a half, [outside the version promise](framebind_core#what-is-promised).
///
/// `Clone`, `Send` and `Sync`: a clone is the same bench, for a keeper to hold.
#[derive(Clone, Default)]
pub struct Bench {
    place: Arc<Place>,
    gate: Arc<Gate>,
}

#[derive(Default)]
struct Gate {
    steps: Mutex<Steps>,
    changed: Condvar,
}

#[derive(Default)]
struct Steps {
    /// The steps since the last [`Bench::hold`].
    count: usize,
    /// The step to hold, counted from 0.
    held: Option<usize>,
    is_holding: bool,
    /// The call that the check waits for has returned.
    has_returned: bool,
}

impl Bench {
    /// One that holds nothing.
    pub fn new() -> Bench {
        Bench::default()
    }

    /// An engine over `keeper`, which takes turns with the others of this bench only.
    pub fn engine<K: SecretKeeper>(&self, keeper: K) -> SecureStoreEngine<K> {
        SecureStoreEngine::at(keeper, Arc::clone(&self.place))
    }

    /// One call to the system begins: it waits here while a check holds it. No lock of the fake
    /// system's is held meanwhile.
    pub fn step(&self) {
        let mut steps = self.lock();
        let is_held = steps.held == Some(steps.count);
        steps.count += 1;
        if !is_held {
            return;
        }
        steps.is_holding = true;
        self.gate.changed.notify_all();
        let held = self
            .gate
            .changed
            .wait_timeout_while(steps, HANG_GUARD * 3, |steps| steps.held.is_some());
        let (mut steps, _) = held.unwrap_or_else(PoisonError::into_inner);
        steps.is_holding = false;
    }

    /// Counts the steps from 0 again and holds the one with this number.
    pub(super) fn hold(&self, step: usize) {
        *self.lock() = Steps {
            held: Some(step),
            ..Steps::default()
        };
    }

    /// Lets the held step go on, and holds none.
    pub(super) fn let_go(&self) {
        self.lock().held = None;
        self.gate.changed.notify_all();
    }

    pub(super) fn count(&self) -> usize {
        self.lock().count
    }

    pub(super) fn call_returned(&self) {
        self.lock().has_returned = true;
        self.gate.changed.notify_all();
    }

    /// Waits until the step is held; `false` when the call returned without coming to it.
    pub(super) fn wait_until_held(&self) -> bool {
        let steps = self.wait_while(|steps| !steps.is_holding && !steps.has_returned);
        steps.is_holding
    }

    /// Whether the call returned within the hang guard.
    pub(super) fn returns(&self) -> bool {
        self.wait_while(|steps| !steps.has_returned).has_returned
    }

    fn wait_while(&self, waits: impl Fn(&Steps) -> bool) -> MutexGuard<'_, Steps> {
        let waited = self
            .gate
            .changed
            .wait_timeout_while(self.lock(), HANG_GUARD, |steps| waits(steps));
        waited.unwrap_or_else(PoisonError::into_inner).0
    }

    /// A poisoned lock is taken over: nothing panics under it.
    fn lock(&self) -> MutexGuard<'_, Steps> {
        self.gate
            .steps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for Bench {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bench")
            .field("steps", &self.count())
            .finish_non_exhaustive()
    }
}
