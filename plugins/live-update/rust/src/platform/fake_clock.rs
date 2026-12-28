//! What this crate's own tests change in the engine and wait for: a clock that only a test moves, a
//! gate that parks a show, and waits for what the engine's threads did.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{MutexGuard, PoisonError};
use std::time::Duration;

use super::shared::{Shared, State};
use super::{LiveSurface, LiveUpdateEngine};

/// Only stops a hang.
const HANG_GUARD: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct FakeTime {
    pub(super) now: Duration,
    /// How many times a thread was about to wait for time to pass or for a change.
    waits: usize,
    /// The time at which the last of them looked at the clock.
    looked_at: Duration,
}

#[derive(Default)]
pub(crate) struct Seams {
    /// Where the next show says that it came, and what it waits for before the engine looks at it.
    show_gate: Option<(Sender<()>, Receiver<()>)>,
    pub(super) refuses_thread: bool,
}

impl<S: LiveSurface> Shared<S> {
    /// Counts a wait on the fake clock, which then has no end: `advance` tells of a new time.
    pub(super) fn note_wait<'a>(
        &self,
        mut state: MutexGuard<'a, State>,
        end: Option<Duration>,
    ) -> (MutexGuard<'a, State>, Option<Duration>) {
        let Some(fake) = &mut state.clock.fake else {
            return (state, end);
        };
        fake.waits += 1;
        fake.looked_at = fake.now;
        self.seen.notify_all();
        (state, None)
    }

    pub(super) fn pass_show_gate(&self) {
        let gate = self.lock().seams.show_gate.take();
        if let Some((came, go)) = gate {
            let _ = came.send(());
            let _ = go.recv_timeout(HANG_GUARD);
        }
    }

    fn wait_until_seen(&self, what: &str, is_seen: impl Fn(&State) -> bool) {
        let (state, waited) = self
            .seen
            .wait_timeout_while(self.lock(), HANG_GUARD, |state| !is_seen(state))
            .unwrap_or_else(PoisonError::into_inner);
        drop(state);
        assert!(!waited.timed_out(), "{what}");
    }

    pub(crate) fn wait_for_waits(&self, count: usize) {
        self.wait_until_seen("a thread waits", |state| {
            state.clock.fake.as_ref().is_some_and(|f| f.waits >= count)
        });
    }
}

impl<S: LiveSurface> LiveUpdateEngine<S> {
    pub(crate) fn with_fake_clock(surface: S) -> LiveUpdateEngine<S> {
        let engine = LiveUpdateEngine::new(surface);
        engine.shared.lock().clock.fake = Some(FakeTime::default());
        engine
    }

    pub(crate) fn advance(&self, millis: u32) {
        let mut state = self.shared.lock();
        let fake = state.clock.fake.as_mut().expect("a fake clock");
        fake.now += Duration::from_millis(millis.into());
        drop(state);
        self.shared.changed.notify_all();
    }

    /// Moves the clock and waits until the one thread that waits looked at the new time and waits
    /// again.
    pub(crate) fn advance_and_look(&self, millis: u32) {
        self.advance(millis);
        let what = "a thread looks at the new time";
        self.shared.wait_until_seen(what, |state| {
            let fake = state.clock.fake.as_ref();
            fake.is_some_and(|fake| fake.looked_at == fake.now)
        });
    }

    /// Parks the next show before the engine looks at it: it says so on the first channel and waits
    /// for the second.
    pub(crate) fn park_next_show(&self) -> (Receiver<()>, Sender<()>) {
        let (came_to, came) = mpsc::channel();
        let (go, go_from) = mpsc::channel();
        self.shared.lock().seams.show_gate = Some((came_to, go_from));
        (came, go)
    }

    /// Waits until the close began, and gave the pace thread its work.
    pub(crate) fn wait_for_close(&self) {
        self.shared.wait_until_seen("the close begins", |state| {
            state.is_closed && !state.pace.is_removal_due && !state.pace.is_removing
        });
    }

    /// Waits until the close began, and the thread that removes beside the pace thread is over.
    pub(crate) fn wait_for_close_thread(&self) {
        self.shared
            .wait_until_seen("the close thread ends", |state| {
                state.is_closed && !state.pace.is_close_removing
            });
    }

    pub(crate) fn is_removal_over(&self) -> bool {
        !self.shared.lock().pace.is_busy()
    }

    /// Whether no thread of the engine's runs and no call uses the surface.
    pub(crate) fn is_idle(&self) -> bool {
        let state = self.shared.lock();
        !state.pace.has_thread && !state.pace.is_busy() && !state.is_in_call
    }

    /// Whether the pace thread is gone, or looked at the time that it is and waits for a later one.
    pub(crate) fn has_paused(&self) -> bool {
        let state = self.shared.lock();
        let has_looked = |fake: &FakeTime| fake.looked_at == fake.now;
        !state.pace.has_thread
            || !state.pace.is_busy() && state.clock.fake.as_ref().is_some_and(has_looked)
    }

    pub(crate) fn wait_for_pace_end(&self) {
        self.shared
            .wait_until_seen("the pace thread ends", |s| !s.pace.has_thread);
    }

    pub(crate) fn refuse_pace_thread(&self) {
        self.shared.lock().seams.refuses_thread = true;
    }
}
