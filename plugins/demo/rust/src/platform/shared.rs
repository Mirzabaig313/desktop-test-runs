//! State shared by the engine's calls and its tick thread, under one lock. One condition variable
//! tells of every change. The source and the host are never called under the lock.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_core::plugin::HalfCall;

use super::ticks::Ticks;

/// Holds no source, so the tick thread does not keep the half alive.
#[derive(Default)]
pub(super) struct Shared {
    state: Mutex<State>,
    pub(super) changed: Condvar,
    #[cfg(test)]
    pub(super) looked: Condvar,
}

#[derive(Default)]
pub(super) struct State {
    /// The waiting slow calls by id, and whether each was cancelled.
    slow: HashMap<u64, bool>,
    pub(super) ticks: Ticks,
    #[cfg(test)]
    pub(super) fake: super::fake_clock::FakeClock,
}

impl Shared {
    /// A poisoned lock is taken over: no foreign code runs under it, so the state is whole.
    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until `is_done`, at most `millis`. True when the time passed first.
    pub(super) fn wait_millis<'a>(
        &'a self,
        state: MutexGuard<'a, State>,
        millis: u32,
        is_done: impl Fn(&State) -> bool,
    ) -> (MutexGuard<'a, State>, bool) {
        #[cfg(test)]
        if state.fake.is_used {
            return self.wait_fake_millis(state, millis, is_done);
        }
        let time = Duration::from_millis(millis.into());
        let (state, waited) = self
            .changed
            .wait_timeout_while(state, time, |state| !is_done(state))
            .unwrap_or_else(PoisonError::into_inner);
        (state, waited.timed_out())
    }

    /// Waits `millis` for `call`. False when a cancel or the close ended the wait.
    pub(super) fn wait_slow(&self, call: &HalfCall, millis: u32) -> bool {
        let id = call.id();
        let mut state = self.lock();
        // A cancel that came before this insert found nothing to mark, but the host had set the
        // call's flag by then.
        state.slow.insert(id, call.is_cancelled());
        #[cfg(test)]
        self.changed.notify_all();
        let (mut state, passed) =
            self.wait_millis(state, millis, |state| state.slow.get(&id) != Some(&false));
        state.slow.remove(&id);
        drop(state);
        #[cfg(test)]
        self.changed.notify_all();
        passed
    }

    pub(super) fn cancel_slow(&self, id: u64) {
        if let Some(is_cancelled) = self.lock().slow.get_mut(&id) {
            *is_cancelled = true;
        }
        self.changed.notify_all();
    }

    pub(super) fn cancel_every_slow(&self) {
        for is_cancelled in self.lock().slow.values_mut() {
            *is_cancelled = true;
        }
        self.changed.notify_all();
    }

    /// Whether the app listens, and how many slow calls wait.
    pub(super) fn counts(&self) -> (bool, usize) {
        let state = self.lock();
        (state.ticks.is_listened_to(), state.slow.len())
    }
}

#[cfg(test)]
impl State {
    pub(super) fn slow_calls(&self) -> usize {
        self.slow.len()
    }
}
