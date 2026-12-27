//! The seams of this crate's own tests, over the held clock of [`testing`](super::testing): a gate
//! that parks a show or a schedule before the engine looks at it, threads that the OS refuses, and
//! waits for what the engine's threads did.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{MutexGuard, PoisonError};
use std::time::Duration;

use super::shared::{Shared, State};
use super::{NoticeEngine, NoticeSurface, testing};

/// A hang guard only.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// What a test changes in the engine's way.
#[derive(Default)]
pub(super) struct Seams {
    /// Where the next post says that it came, and what it waits for before the engine looks at it.
    post_gate: Option<(Sender<()>, Receiver<()>)>,
    /// The OS starts no thread.
    refuses_threads: bool,
    /// How many times a thread was about to wait for time to pass or for a change.
    waits: usize,
    /// The held time at which the last of them looked at the clock.
    looked_at: Duration,
    /// A schedule waits for the second removal of its id.
    pub(super) awaits_second: bool,
    /// The close knows until when it waits.
    pub(super) is_close_waiting: bool,
}

impl<S: NoticeSurface> Shared<S> {
    /// Counts a wait.
    pub(super) fn note_wait<'a>(&self, mut state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        state.seams.waits += 1;
        state.seams.looked_at = state.clock.now();
        self.seen.notify_all();
        state
    }

    pub(super) fn pass_post_gate(&self) {
        let gate = self.lock().seams.post_gate.take();
        if let Some((came, go)) = gate {
            let _ = came.send(());
            let _ = go.recv_timeout(HANG_GUARD);
        }
    }

    pub(super) fn refuses_thread(&self) -> bool {
        self.lock().seams.refuses_threads
    }

    fn wait_until_seen(&self, what: &str, is_seen: impl Fn(&State) -> bool) {
        let (state, waited) = self
            .seen
            .wait_timeout_while(self.lock(), HANG_GUARD, |state| !is_seen(state))
            .unwrap_or_else(PoisonError::into_inner);
        drop(state);
        assert!(!waited.timed_out(), "{what}");
    }

    pub(super) fn wait_for_waits(&self, count: usize) {
        self.wait_until_seen("a thread waits", |state| state.seams.waits >= count);
    }
}

impl<S: NoticeSurface> NoticeEngine<S> {
    /// Moves the clock.
    pub(super) fn advance(&self, millis: u32) {
        testing::pass_time(self, millis);
    }

    /// Moves the clock and waits until the pace thread, the one that waits, looked at the new time
    /// and waits again with nothing in hand, so a test can say what it did.
    pub(super) fn advance_and_look(&self, millis: u32) {
        self.advance(millis);
        let what = "the pace thread looks at the new time";
        self.shared.wait_until_seen(what, |state| {
            let has_looked = state.seams.looked_at == state.clock.now();
            has_looked && state.jobs.is_empty() && !state.is_pace_removing
        });
    }

    /// Waits until the removal that the pace thread makes is over and filed.
    pub(super) fn wait_for_pace_removal(&self) {
        self.shared
            .wait_until_seen("the removal is over", |state| !state.is_pace_removing);
    }

    /// Parks the next show or schedule before the engine looks at it: it says so on the first
    /// channel and waits for the second.
    pub(super) fn park_next_post(&self) -> (Receiver<()>, Sender<()>) {
        let (came_to, came) = mpsc::channel();
        let (go, go_from) = mpsc::channel();
        self.shared.lock().seams.post_gate = Some((came_to, go_from));
        (came, go)
    }

    pub(super) fn wait_for_pace_end(&self) {
        self.shared
            .wait_until_seen("the pace thread ends", |s| !s.has_pace_thread);
    }

    pub(super) fn refuse_threads(&self, refuses: bool) {
        self.shared.lock().seams.refuses_threads = refuses;
    }

    /// Waits until the close has its end and waits for it.
    pub(super) fn wait_for_the_closes_wait(&self) {
        self.shared
            .wait_until_seen("the close waits", |state| state.seams.is_close_waiting);
    }

    /// Moves the clock and waits until `threads` of them looked at the new time and wait again.
    pub(super) fn advance_with_waiting(&self, millis: u32, threads: usize) {
        let before = self.shared.lock().seams.waits;
        self.advance(millis);
        self.shared.wait_for_waits(before + threads);
    }

    /// Waits until `count` removals of `id` came.
    pub(super) fn wait_for_removals_of(&self, id: u32, count: u64) {
        let id = crate::NotificationId::new(id);
        while self.shared.lock().debts.removals_of(id) < count {
            std::thread::yield_now();
        }
    }

    /// Waits until a schedule waits for the second removal of its id.
    pub(super) fn wait_for_a_waiting_schedule(&self) {
        self.shared
            .wait_until_seen("a schedule waits", |state| state.seams.awaits_second);
    }

    /// The answers held and the methods that run.
    pub(super) fn counts(&self) -> (usize, usize) {
        let state = self.shared.lock();
        (state.held.len(), state.jobs.len())
    }
}
