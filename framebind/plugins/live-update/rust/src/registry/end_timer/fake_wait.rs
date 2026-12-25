//! A wait that ends when a test says so.

use std::sync::{MutexGuard, PoisonError};
use std::time::Duration;

use super::{EndTimer, TimerState};

#[derive(Default)]
pub(crate) struct FakeWait {
    /// Every wait the thread began, in ms.
    waits: Vec<u32>,
    /// The thread waits now.
    is_waiting: bool,
    is_over: bool,
}

impl EndTimer {
    pub(super) fn fake_wait<'a>(
        &'a self,
        mut state: MutexGuard<'a, TimerState>,
        wait_ms: u32,
    ) -> MutexGuard<'a, TimerState> {
        if let Some(fake) = &mut state.fake {
            fake.waits.push(wait_ms);
            fake.is_waiting = true;
        }
        self.changed.notify_all();
        let waits = |state: &mut TimerState| {
            !state.is_stopped && state.fake.as_ref().is_some_and(|fake| !fake.is_over)
        };
        let mut state = self
            .changed
            .wait_while(state, waits)
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(fake) = &mut state.fake {
            fake.is_over = false;
            fake.is_waiting = false;
        }
        state
    }

    /// Has the next real wait take `wait_ms`.
    pub(crate) fn shorten_wait(&self, wait_ms: u32) {
        self.lock().next_wait_ms = wait_ms;
    }

    pub(crate) fn use_fake(&self) {
        self.lock().fake = Some(FakeWait::default());
    }

    /// Waits until `is_so`, with a hang guard.
    fn wait_until(&self, what: &str, is_so: impl Fn(&TimerState) -> bool) {
        let guard = Duration::from_secs(10);
        let (state, waited) = self
            .changed
            .wait_timeout_while(self.lock(), guard, |state| !is_so(state))
            .unwrap_or_else(PoisonError::into_inner);
        drop(state);
        assert!(!waited.timed_out(), "{what}");
    }

    /// Every wait begun so far, once `count` of them have.
    pub(crate) fn waits(&self, count: usize) -> Vec<u32> {
        self.wait_until("the thread waits", |state| {
            state.fake.as_ref().is_some_and(|f| f.waits.len() >= count)
        });
        let state = self.lock();
        state.fake.as_ref().expect("checked above").waits.clone()
    }

    /// The wait under way is over. Returns once the thread sent its wake, and waits again or
    /// left.
    pub(crate) fn end_wait(&self) {
        self.wait_until("the thread waits", |state| {
            state.fake.as_ref().is_some_and(|fake| fake.is_waiting)
        });
        let mut state = self.lock();
        let fake = state.fake.as_mut().expect("checked above");
        fake.is_over = true;
        let begun = fake.waits.len();
        drop(state);
        self.changed.notify_all();
        self.wait_until("the thread sends its wake", |state| {
            let fake = state.fake.as_ref();
            !state.has_thread || fake.is_some_and(|fake| fake.waits.len() > begun)
        });
    }

    pub(crate) fn has_thread(&self) -> bool {
        self.lock().has_thread
    }

    pub(crate) fn wait_until_gone(&self) {
        self.wait_until("the thread leaves", |state| !state.has_thread);
    }
}
