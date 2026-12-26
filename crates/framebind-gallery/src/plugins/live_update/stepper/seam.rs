//! What a test uses to drive the step thread: the clock is the test's. The thread waits for a
//! command or for [`TEST_WAIT`], which no test lets pass, so the test sends each step itself
//! and waits for the thread to have sent it. The state is per thread, so tests that run in
//! parallel do not meet.
//!
//! The seam is on in every test build of the gallery, not only where a test installs it (the
//! testing guideline asks for the second): a test that opens the Plugins page builds the card and
//! may switch the step thread on without knowing of this module, and a thread that waited the
//! real period would send steps by the wall clock into that test.

use std::cell::{Cell, RefCell};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::time::Duration;

use super::Command;

/// The wait the thread gets in a test, in place of the real period.
const TEST_WAIT: Duration = Duration::from_secs(3600);
/// How long a test waits for the thread's answer before it calls the thread hung; a guard, not
/// a pace.
pub(super) const HANG_GUARD: Duration = Duration::from_secs(10);

thread_local! {
    static NEWEST: RefCell<Option<SyncSender<Command>>> = const { RefCell::new(None) };
    static REQUESTED: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// A card was built: what the last test's card started is forgotten.
pub(crate) fn card_built() {
    NEWEST.with_borrow_mut(|newest| *newest = None);
    REQUESTED.set(None);
}

/// A thread was started with `commands`.
pub(super) fn started(commands: &SyncSender<Command>) {
    NEWEST.with_borrow_mut(|newest| *newest = Some(commands.clone()));
}

/// Records the period the card asked for and gives the thread the test's wait.
pub(super) fn wait_for(requested: Duration) -> Duration {
    REQUESTED.set(Some(requested));
    TEST_WAIT
}

/// The period the newest thread was asked to wait between steps.
pub(crate) fn requested_period() -> Option<Duration> {
    REQUESTED.get()
}

/// The newest step thread of this test, if one was started since the card was built.
pub(crate) fn try_driver() -> Option<Driver> {
    NEWEST.with_borrow(|newest| newest.clone().map(|commands| Driver { commands }))
}

/// The newest step thread of this test.
pub(crate) fn driver() -> Driver {
    try_driver().expect("the card started no step thread")
}

/// A test's hold on one step thread.
pub(crate) struct Driver {
    commands: SyncSender<Command>,
}

impl Driver {
    /// Asks the thread to send one step as a second passing would, and returns once the
    /// command is queued, not when the step is sent.
    pub(crate) fn send_step(&self) {
        assert!(
            self.commands.send(Command::Step).is_ok(),
            "the thread had ended"
        );
    }

    /// Makes the thread send one step as a second passing would, and returns when it has sent
    /// it. The app delivers the step at its next frame or delivery.
    pub(crate) fn step(&self) {
        self.send_step();
        assert!(
            self.reaches_barrier(),
            "the thread ended before it sent its step"
        );
    }

    /// Whether the thread has ended: it answers no command once it has, whether it was stopped,
    /// found its receiver gone, or lost its owner.
    pub(crate) fn has_ended(&self) -> bool {
        !self.reaches_barrier()
    }

    /// Whether the thread answers a barrier: every command before it has been done.
    fn reaches_barrier(&self) -> bool {
        let (done, answer) = mpsc::sync_channel(1);
        if self.commands.send(Command::Barrier(done)).is_err() {
            return false;
        }
        match answer.recv_timeout(HANG_GUARD) {
            Ok(()) => true,
            // The thread ended with the barrier still queued, and its drop closed `done`.
            Err(RecvTimeoutError::Disconnected) => false,
            Err(RecvTimeoutError::Timeout) => panic!("the step thread hung"),
        }
    }
}
