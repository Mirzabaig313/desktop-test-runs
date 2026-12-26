//! The one end of a pick: what the picker tells on the main thread, and the wait for it on the
//! pick's thread.
//!
//! One lock guards the end. The first end counts; a later one is let go with the lock free, since
//! it may hold a file.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use framebind_plugin_file_picker::platform::ErrorCode;

use crate::source::PickedFile;

/// How a pick's picker ended.
pub(crate) enum Outcome {
    Picked(Box<dyn PickedFile>),
    /// The user closed it with no file.
    Closed,
    Failed(ErrorCode),
}

#[derive(Default)]
struct State {
    is_refused: bool,
    has_ended: bool,
    /// The first end, until the wait takes it.
    outcome: Option<Outcome>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    ended: Condvar,
}

impl Shared {
    /// A poisoned lock is taken over: no foreign code runs under it, so the state is whole.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the pick with `outcome`, unless it ended already.
    fn end(&self, outcome: Outcome) {
        let mut state = self.lock();
        let late = if state.has_ended {
            Some(outcome)
        } else {
            state.has_ended = true;
            state.outcome = Some(outcome);
            None
        };
        drop(state);
        self.ended.notify_all();
        drop(late);
    }
}

/// The wait of one pick, on the pick's own thread.
pub(crate) struct OutcomeWait(Arc<Shared>);

/// The picker's side of a pick: whichever of its methods comes first is the pick's end. Dropped
/// with none called, it ends the pick `ErrorCode::Unreadable`, so no lost callback and no panic
/// leaves the pick waiting.
pub(crate) struct PickAnswer(Arc<Shared>);

/// Tells that a picker did not show, for whoever does not hold its [`PickAnswer`]. Dropped, it
/// tells nothing.
pub(crate) struct PickFailure(Arc<Shared>);

/// The cancel's side of a pick.
pub(crate) struct PickRefusal(Arc<Shared>);

/// The three sides of a new pick.
pub(crate) fn new_pick() -> (OutcomeWait, PickAnswer, PickRefusal) {
    let shared = Arc::<Shared>::default();
    (
        OutcomeWait(Arc::clone(&shared)),
        PickAnswer(Arc::clone(&shared)),
        PickRefusal(shared),
    )
}

impl OutcomeWait {
    /// Waits for the end, with no deadline.
    pub(crate) fn wait(self) -> Outcome {
        let mut state = self
            .0
            .ended
            .wait_while(self.0.lock(), |state| state.outcome.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        state
            .outcome
            .take()
            .expect("the wait ends with an outcome, which only it takes")
    }
}

#[cfg_attr(
    not(any(target_vendor = "apple", test)),
    expect(dead_code, reason = "only a picker answers, and this target has none")
)]
impl PickAnswer {
    /// Whether the pick still waits: a picker not yet shown is not shown once it does not.
    pub(crate) fn is_wanted(&self) -> bool {
        let state = self.0.lock();
        !state.is_refused && !state.has_ended
    }

    /// A second hand on the same pick, for its failure only.
    pub(crate) fn failure(&self) -> PickFailure {
        PickFailure(Arc::clone(&self.0))
    }

    /// The user picked `file`.
    pub(crate) fn picked(&self, file: Box<dyn PickedFile>) {
        self.0.end(Outcome::Picked(file));
    }

    /// The user closed the picker with no file.
    pub(crate) fn closed(&self) {
        self.0.end(Outcome::Closed);
    }

    /// The picker could not be shown, or gave nothing to read.
    pub(crate) fn failed(&self) {
        self.0.end(Outcome::Failed(ErrorCode::Unreadable));
    }
}

#[cfg_attr(
    not(any(target_vendor = "apple", test)),
    expect(dead_code, reason = "only a picker fails, and this target has none")
)]
impl PickFailure {
    /// Ends the pick `ErrorCode::Unreadable`, unless it ended already.
    pub(crate) fn failed(&self) {
        self.0.end(Outcome::Failed(ErrorCode::Unreadable));
    }
}

impl Drop for PickAnswer {
    fn drop(&mut self) {
        self.0.end(Outcome::Failed(ErrorCode::Unreadable));
    }
}

impl PickRefusal {
    /// From now on the pick is not wanted, but its wait goes on.
    pub(crate) fn refuse(&self) {
        self.0.lock().is_refused = true;
    }

    /// Ends the pick's wait as cancelled.
    pub(crate) fn end(&self) {
        self.0.end(Outcome::Failed(ErrorCode::Cancelled));
    }
}
