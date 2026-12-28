use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::platform::turns::Place;
use crate::platform::{SecretKeeper, SecureStoreEngine};

/// Each wait ends by the event it waits for; this only stops a hang. A step that is held goes on
/// after three times as long.
pub(super) const HANG_GUARD: Duration = Duration::from_secs(10);

/// The steps of a [`FakeSystem`](super::FakeSystem)'s keeper, where a check can hold it, and the
/// place where its engines take turns.
///
/// For the tests of a half, [outside the version promise](framebind_core#what-is-promised).
///
/// A clone is the same bench, for a keeper to hold.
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
    count: usize,
    /// Counted from 0.
    held: Option<usize>,
    is_holding: bool,
    has_returned: bool,
}

impl Bench {
    /// One that holds nothing.
    pub fn new() -> Bench {
        Bench::default()
    }

    /// An engine over `keeper`, which takes turns only with the others of this bench.
    pub fn engine<K: SecretKeeper>(&self, keeper: K) -> SecureStoreEngine<K> {
        SecureStoreEngine::at(keeper, Arc::clone(&self.place))
    }

    /// Call it at the start of each call to the system, with no lock held: it waits here while a
    /// check holds the step.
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

    /// `false` when the call returned without coming to the step.
    pub(super) fn wait_until_held(&self) -> bool {
        let steps = self.wait_while(|steps| !steps.is_holding && !steps.has_returned);
        steps.is_holding
    }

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
