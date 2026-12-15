//! The thread behind "Advance every second": it wakes once a second and sends the UI thread a
//! step, so the card steps also while the app is in the background. A frame ticker cannot do
//! that: a host that draws no frame in the background never runs it, while a value sent through
//! a [`UiSender`] is delivered without a frame.
//!
//! One thread belongs to one [`StepThread`], and the card holds at most one. The thread is named
//! [`THREAD_NAME`], sends only run numbers (never text), and ends when its owner is dropped
//! (the owner sends `Stop`, and dropping the owner's end of the queue ends it too), when a send
//! finds the receiver gone (its page popped, or the app dropped), and when a panic in the host's
//! wake hook unwinds out of a send; the last one tells the card with [`StepEvent::Ended`], so the
//! card's switch goes off. It is never joined: the UI thread does not wait for it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::Duration;

use framebind_core::{UiSendError, UiSender};

#[cfg(test)]
pub(crate) mod seam;
#[cfg(test)]
mod tests;

/// How long the thread waits between two steps.
pub(super) const STEP_PERIOD: Duration = Duration::from_millis(1_000);
/// The thread's name: at most 15 bytes, which is all Linux keeps.
const THREAD_NAME: &str = "gallery-steps";
/// How many commands may wait for the thread. Production sends one (`Stop`), and a refused
/// `Stop` needs no retry: the owner's end of the queue is dropped right after, which ends the
/// thread as well.
const MAX_QUEUED_COMMANDS: usize = 4;

/// What the thread tells the card, through its [`UiSender`]. Each carries the run it belongs to.
pub(super) enum StepEvent {
    /// A period ran out: step the bar.
    Step(u32),
    /// The thread ended because the host's wake hook panicked in a send: the card switches
    /// "Advance every second" off. Queued by the send that follows the panic, and delivered at
    /// the next delivery even when that send's hook panics again.
    Ended(u32),
}

/// What the owner tells the thread.
enum Command {
    /// End now.
    Stop,
    /// Send a step now, as a period that ran out would.
    #[cfg(test)]
    Step,
    /// Answer on the channel once every command before this one is done.
    #[cfg(test)]
    Barrier(SyncSender<()>),
}

/// The running step thread. Dropping it ends the thread.
pub(super) struct StepThread {
    commands: SyncSender<Command>,
}

impl StepThread {
    /// UI thread: starts the thread, which sends `run` through `steps` once a [`STEP_PERIOD`].
    /// Returns `None`, with no thread, when the system refuses to start one; the card then
    /// stays off.
    pub(super) fn start(steps: UiSender<StepEvent>, run: u32) -> Option<StepThread> {
        let period = wait_for(STEP_PERIOD);
        let (commands, queue) = mpsc::sync_channel(MAX_QUEUED_COMMANDS);
        thread::Builder::new()
            .name(THREAD_NAME.into())
            .spawn(move || thread_body(&queue, period, &steps, run))
            .ok()?;
        #[cfg(test)]
        seam::started(&commands);
        Some(StepThread { commands })
    }
}

impl Drop for StepThread {
    fn drop(&mut self) {
        // Refused when the thread has ended or the queue is full: either way the end of the
        // queue dropped with `self` ends the thread.
        let _ = self.commands.try_send(Command::Stop);
    }
}

/// The wait the thread gets for the period `start` asks for. Production waits that period. A
/// test build always uses the seam's version, which records the request and gives the thread a
/// wait no test outlives (a test uses no wall clock), so `start`'s request is the one tested.
#[cfg(not(test))]
fn wait_for(requested: Duration) -> Duration {
    requested
}

#[cfg(test)]
use seam::wait_for;

/// The thread's whole run: the loop, and, when a panic ended it, the card's notice.
fn thread_body(queue: &Receiver<Command>, period: Duration, steps: &UiSender<StepEvent>, run: u32) {
    if guarded(|| run_steps(queue, period, || send_step(steps, run))) {
        return;
    }
    // The hook may panic again; the event is queued before it is called.
    guarded(|| {
        let _ = steps.send(StepEvent::Ended(run));
    });
}

/// The thread's loop: a step each time `period` passes with no command, until `Stop`, until the
/// owner's end of the queue is gone, or until `step` returns false.
fn run_steps(queue: &Receiver<Command>, period: Duration, mut step: impl FnMut() -> bool) {
    loop {
        let due = match queue.recv_timeout(period) {
            Err(RecvTimeoutError::Timeout) => true,
            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            #[cfg(test)]
            Ok(Command::Step) => true,
            #[cfg(test)]
            Ok(Command::Barrier(done)) => {
                // The test may have stopped waiting; nothing is lost.
                let _ = done.send(());
                false
            }
        };
        if due && !step() {
            return;
        }
    }
}

/// Sends one step. False when the receiver is gone (its page was popped or the app dropped),
/// which ends the thread; a full queue skips this step and keeps going.
fn send_step(steps: &UiSender<StepEvent>, run: u32) -> bool {
    !matches!(
        steps.send(StepEvent::Step(run)),
        Err(UiSendError::Closed(_))
    )
}

/// Runs `body` so that a panic ends only this thread, and a panic payload whose own drop panics
/// is leaked rather than unwound again. False when `body` panicked. The only code that can
/// panic in the thread is the host's wake hook, which `UiSender::send` calls.
fn guarded(body: impl FnOnce()) -> bool {
    let Err(payload) = catch_unwind(AssertUnwindSafe(body)) else {
        return true;
    };
    if let Err(second) = catch_unwind(AssertUnwindSafe(move || drop(payload))) {
        std::mem::forget(second);
    }
    false
}
