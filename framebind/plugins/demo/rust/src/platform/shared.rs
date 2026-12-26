//! What the engine's calls, its hooks and its tick thread share, and the one place that waits for
//! time to pass.
//!
//! One lock guards it all, and one condition variable tells of every change. No code of a source's
//! or of the host's runs under the lock.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_core::plugin::HalfCall;

use super::ticks::Ticks;

/// It holds no source, so the tick thread does not keep the half alive.
#[derive(Default)]
pub(super) struct Shared {
    state: Mutex<State>,
    /// Told of every change of `state` that a wait looks for.
    pub(super) changed: Condvar,
    /// Told when a wait looked at the tests' clock.
    #[cfg(test)]
    pub(super) looked: Condvar,
}

#[derive(Default)]
pub(super) struct State {
    /// The slow calls that wait, by id, and whether each was cancelled.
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

    /// Waits until `is_done`, at most `millis`. Whether the whole time passed with it not done.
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

    /// Waits `millis` for the slow `call`, on its own thread. False when a cancel or the close
    /// ended the wait.
    pub(super) fn wait_slow(&self, call: &HalfCall, millis: u32) -> bool {
        let id = call.id();
        let mut state = self.lock();
        // A cancel that came before this found no call to end; the host set the call's flag
        // before it.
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
