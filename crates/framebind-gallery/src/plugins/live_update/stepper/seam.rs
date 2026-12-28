//! Lets a test drive the step thread without a clock: it sends each step itself and waits until the
//! thread has passed it on. The state is per thread, so parallel tests do not meet.
//!
//! It is on in every test build. Any test that opens the Plugins page may switch the thread on, and
//! real periods would send steps into it.

use std::cell::{Cell, RefCell};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::time::Duration;

use super::Command;

/// In place of the real period.
const TEST_WAIT: Duration = Duration::from_secs(3600);
/// After this long without an answer the thread counts as hung.
pub(super) const HANG_GUARD: Duration = Duration::from_secs(10);

thread_local! {
    static NEWEST: RefCell<Option<SyncSender<Command>>> = const { RefCell::new(None) };
    static REQUESTED: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// A card was built. Forgets what the last one started.
pub(crate) fn card_built() {
    NEWEST.with_borrow_mut(|newest| *newest = None);
    REQUESTED.set(None);
}

pub(super) fn started(commands: &SyncSender<Command>) {
    NEWEST.with_borrow_mut(|newest| *newest = Some(commands.clone()));
}

/// Records the period asked for, and returns the test's wait.
pub(super) fn wait_for(requested: Duration) -> Duration {
    REQUESTED.set(Some(requested));
    TEST_WAIT
}

/// The period that the newest thread asked for.
pub(crate) fn requested_period() -> Option<Duration> {
    REQUESTED.get()
}

/// The newest step thread, if one was started since the card was built.
pub(crate) fn try_driver() -> Option<Driver> {
    NEWEST.with_borrow(|newest| newest.clone().map(|commands| Driver { commands }))
}

pub(crate) fn driver() -> Driver {
    try_driver().expect("the card started no step thread")
}

/// A test's hold on one step thread.
pub(crate) struct Driver {
    commands: SyncSender<Command>,
}

impl Driver {
    /// Queues a step and returns before the thread has sent it.
    pub(crate) fn send_step(&self) {
        assert!(
            self.commands.send(Command::Step).is_ok(),
            "the thread had ended"
        );
    }

    /// Makes the thread send a step and waits for it. The app delivers it at its next frame or
    /// delivery.
    pub(crate) fn step(&self) {
        self.send_step();
        assert!(
            self.reaches_barrier(),
            "the thread ended before it sent its step"
        );
    }

    pub(crate) fn has_ended(&self) -> bool {
        !self.reaches_barrier()
    }

    /// Whether the thread answers, having done every command before this one.
    fn reaches_barrier(&self) -> bool {
        let (done, answer) = mpsc::sync_channel(1);
        if self.commands.send(Command::Barrier(done)).is_err() {
            return false;
        }
        match answer.recv_timeout(HANG_GUARD) {
            Ok(()) => true,
            // The thread ended with the barrier still queued.
            Err(RecvTimeoutError::Disconnected) => false,
            Err(RecvTimeoutError::Timeout) => panic!("the step thread hung"),
        }
    }
}
