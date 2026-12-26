//! The tests' clock and seams: time that only a test moves, and points where a test parks a
//! thread or is told of one.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{MutexGuard, PoisonError};
use std::time::Duration;

use super::shared::{Shared, State};
use super::{DemoEngine, DemoSource};

/// A hang guard only.
const HANG_GUARD: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct FakeClock {
    pub(super) is_used: bool,
    now_ms: u64,
    /// How many timed waits began.
    waits: usize,
    /// How many times a timed wait looked at the clock.
    looks: usize,
    tick_threads: usize,
    tick_threads_made: usize,
    park: Option<(Sender<()>, Receiver<()>)>,
    waiting: Option<Sender<()>>,
}

impl FakeClock {
    /// Tells the test that a thread is about to wait for the tick being sent.
    pub(super) fn tell_if_waiting(&self, waits: bool) {
        if waits && let Some(waiting) = &self.waiting {
            let _ = waiting.send(());
        }
    }
}

impl Shared {
    pub(super) fn wait_fake_millis<'a>(
        &'a self,
        mut state: MutexGuard<'a, State>,
        millis: u32,
        is_done: impl Fn(&State) -> bool,
    ) -> (MutexGuard<'a, State>, bool) {
        let end_ms = state.fake.now_ms + u64::from(millis);
        state.fake.waits += 1;
        self.changed.notify_all();
        let state = self
            .changed
            .wait_while(state, |state| {
                state.fake.looks += 1;
                self.looked.notify_all();
                !is_done(state) && state.fake.now_ms < end_ms
            })
            .unwrap_or_else(PoisonError::into_inner);
        let passed = !is_done(&state);
        (state, passed)
    }

    pub(super) fn note_tick_thread(&self, starts: bool) {
        let mut state = self.lock();
        if starts {
            state.fake.tick_threads += 1;
            state.fake.tick_threads_made += 1;
        } else {
            state.fake.tick_threads -= 1;
        }
        drop(state);
        self.changed.notify_all();
    }

    pub(super) fn park_between_listeners(&self) {
        let park = self.lock().fake.park.take();
        if let Some((parked, go)) = park {
            let _ = parked.send(());
            let _ = go.recv_timeout(HANG_GUARD);
        }
    }

    /// Waits until `ready`, with a hang guard.
    fn wait_until(&self, what: &str, ready: impl Fn(&State) -> bool) {
        let (state, waited) = self
            .changed
            .wait_timeout_while(self.lock(), HANG_GUARD, |state| !ready(state))
            .unwrap_or_else(PoisonError::into_inner);
        drop(state);
        assert!(!waited.timed_out(), "{what}");
    }
}

impl<S: DemoSource> DemoEngine<S> {
    pub(super) fn with_fake_clock(source: S) -> DemoEngine<S> {
        let engine = DemoEngine::new(source);
        engine.shared.lock().fake.is_used = true;
        engine
    }

    pub(super) fn advance(&self, millis: u32) {
        self.shared.lock().fake.now_ms += u64::from(millis);
        self.shared.changed.notify_all();
    }

    /// Moves the clock, and returns once a wait looked at it: for a check that nothing came, with
    /// one timed wait running.
    pub(super) fn advance_and_look(&self, millis: u32) {
        let mut state = self.shared.lock();
        state.fake.now_ms += u64::from(millis);
        let looks = state.fake.looks;
        self.shared.changed.notify_all();
        let (state, waited) = self
            .shared
            .looked
            .wait_timeout_while(state, HANG_GUARD, |state| state.fake.looks == looks)
            .unwrap_or_else(PoisonError::into_inner);
        drop(state);
        assert!(!waited.timed_out(), "a wait looks at the clock");
    }

    /// Waits until `count` timed waits began, so that the next `advance` counts for each.
    pub(super) fn wait_for_waits(&self, count: usize) {
        let what = "a timed wait begins";
        self.shared
            .wait_until(what, |state| state.fake.waits >= count);
        assert_eq!(self.shared.lock().fake.waits, count, "no wait more");
    }

    pub(super) fn wait_for_slow_calls(&self, count: usize) {
        self.shared
            .wait_until("that many slow calls wait", |state| {
                state.slow_calls() == count
            });
    }

    pub(super) fn wait_for_tick_threads(&self, count: usize) {
        self.shared.wait_until("the tick thread ends", |state| {
            state.fake.tick_threads == count
        });
    }

    pub(super) fn tick_threads_made(&self) -> usize {
        self.shared.lock().fake.tick_threads_made
    }

    /// Parks the tick thread when its listener ends, before it looks for another one: it says so
    /// on the first channel and waits for the second.
    pub(super) fn park_tick_thread(&self) -> (Receiver<()>, Sender<()>) {
        let (parked_to, parked) = mpsc::channel();
        let (go, go_from) = mpsc::channel();
        self.shared.lock().fake.park = Some((parked_to, go_from));
        (parked, go)
    }

    pub(super) fn tell_when_waiting_for_a_tick(&self) -> Receiver<()> {
        let (waiting_to, waiting) = mpsc::channel();
        self.shared.lock().fake.waiting = Some(waiting_to);
        waiting
    }
}
