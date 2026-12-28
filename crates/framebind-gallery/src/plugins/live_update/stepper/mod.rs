//! The thread behind "Advance every second". It sends the UI thread a step once a second through a
//! [`UiSender`], which delivers without a frame and so also in the background.
//!
//! Dropping the [`StepThread`] ends the thread. It also ends when the receiver is gone, or when the
//! host's wake hook panics in a send, which it reports with [`StepEvent::Ended`]. Nobody joins it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::Duration;

use framebind_core::{UiSendError, UiSender};

#[cfg(test)]
pub(crate) mod seam;
#[cfg(test)]
mod tests;

pub(super) const STEP_PERIOD: Duration = Duration::from_millis(1_000);
/// Linux keeps at most 15 bytes of a thread's name.
const THREAD_NAME: &str = "gallery-steps";
/// The one command in production is `Stop`. If the queue refuses it, the closed queue ends the
/// thread.
const MAX_QUEUED_COMMANDS: usize = 4;

/// What the thread tells the card. Each event carries the number of its run.
pub(super) enum StepEvent {
    /// A period ran out.
    Step(u32),
    /// The host's wake hook panicked, which ended the thread.
    Ended(u32),
}

enum Command {
    Stop,
    /// Send a step at once.
    #[cfg(test)]
    Step,
    /// Answer once every command before this one is done.
    #[cfg(test)]
    Barrier(SyncSender<()>),
}

/// The running step thread. Dropping it ends the thread.
pub(super) struct StepThread {
    commands: SyncSender<Command>,
}

impl StepThread {
    /// Starts a thread that sends `run` once per [`STEP_PERIOD`]. `None` when the system starts
    /// none. UI thread only.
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
        // A refusal is harmless: the queue closes with `self`, which ends the thread too.
        let _ = self.commands.try_send(Command::Stop);
    }
}

/// The time to wait for the period `requested`. Tests replace it, so that no test depends on the
/// wall clock.
#[cfg(not(test))]
fn wait_for(requested: Duration) -> Duration {
    requested
}

#[cfg(test)]
use seam::wait_for;

fn thread_body(queue: &Receiver<Command>, period: Duration, steps: &UiSender<StepEvent>, run: u32) {
    if guarded(|| run_steps(queue, period, || send_step(steps, run))) {
        return;
    }
    // The event is queued before the hook is called, so it arrives even if the hook panics again.
    guarded(|| {
        let _ = steps.send(StepEvent::Ended(run));
    });
}

/// Calls `step` once per `period` until it returns false, a `Stop` arrives, or the owner is gone.
fn run_steps(queue: &Receiver<Command>, period: Duration, mut step: impl FnMut() -> bool) {
    loop {
        let due = match queue.recv_timeout(period) {
            Err(RecvTimeoutError::Timeout) => true,
            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            #[cfg(test)]
            Ok(Command::Step) => true,
            #[cfg(test)]
            Ok(Command::Barrier(done)) => {
                // The test may have stopped waiting.
                let _ = done.send(());
                false
            }
        };
        if due && !step() {
            return;
        }
    }
}

/// False when the receiver is gone, which ends the thread. A full queue only skips this step.
fn send_step(steps: &UiSender<StepEvent>, run: u32) -> bool {
    !matches!(
        steps.send(StepEvent::Step(run)),
        Err(UiSendError::Closed(_))
    )
}

/// Runs `body` and returns false if it panicked. A payload that panics in its own drop is leaked.
/// Only the host's wake hook, which `UiSender::send` calls, can panic here.
fn guarded(body: impl FnOnce()) -> bool {
    let Err(payload) = catch_unwind(AssertUnwindSafe(body)) else {
        return true;
    };
    if let Err(second) = catch_unwind(AssertUnwindSafe(move || drop(payload))) {
        std::mem::forget(second);
    }
    false
}
