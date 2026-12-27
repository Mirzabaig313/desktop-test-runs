//! The thread `framebind-notice-clear`: it waits before a `clear` that a full queue refused is sent
//! again, and then wakes the queue.
//!
//! It runs only while such a `clear` is owed: it is started when one is refused, waits, sends one
//! [`ClearAgain`] and leaves. When the `clear` was taken meanwhile it leaves at once and sends
//! nothing. It is no frame timer, so it works while the app is in the background, and it holds the
//! app weakly, through the `UiSender`.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::{UiSendError, UiSender};
use framebind_text::unwind::drop_panic_payload;

use crate::limits::{FIRST_CLEAR_RETRY_MS, MAX_CLEAR_RETRY_MS};

#[cfg(test)]
mod fake_wait;

const CLEAR_THREAD: &str = "framebind-notice-clear";

/// What the queue's receiver is sent when a wait is over.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ClearAgain;

/// The wait of the `clear` that is owed. One lock guards it, and no other code runs under it.
#[derive(Default)]
pub(crate) struct ClearTimer {
    state: Mutex<TimerState>,
    /// Told of a cancel and a stop, and in tests of every change.
    changed: Condvar,
}

#[derive(Default)]
struct TimerState {
    has_thread: bool,
    /// A `clear` is owed, and no wake was sent for it since the last start.
    is_wanted: bool,
    /// The app is gone.
    is_stopped: bool,
    /// The waits since a `clear` was last taken.
    waits_begun: u32,
    /// The cancels so far. A wait ends when it changes, also when a start follows at once.
    cancels: u32,
    #[cfg(test)]
    fake: Option<fake_wait::FakeWait>,
    /// How long a real wait takes in a test.
    #[cfg(test)]
    real_wait_ms: Option<u32>,
}

impl TimerState {
    /// Whether the wait that began after `cancels` cancels goes on.
    fn is_waited_for(&self, cancels: u32) -> bool {
        self.is_wanted && !self.is_stopped && self.cancels == cancels
    }
}

impl ClearTimer {
    /// A poisoned lock is taken over: only this module's own reads and writes run under it.
    fn lock(&self) -> MutexGuard<'_, TimerState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has `wake` sent after the next wait. When the OS refuses the thread nothing is sent, and
    /// [`is_waiting`](Self::is_waiting) is false.
    pub(crate) fn start(self: &Arc<Self>, wake: &UiSender<ClearAgain>) {
        let mut state = self.lock();
        if state.is_stopped {
            return;
        }
        state.is_wanted = true;
        if state.has_thread {
            return;
        }
        state.has_thread = true;
        drop(state);
        let (timer, wake) = (Arc::clone(self), wake.clone());
        let started = thread::Builder::new()
            .name(CLEAR_THREAD.to_owned())
            .spawn(move || timer.run(&wake));
        if started.is_err() {
            self.lock().has_thread = false;
        }
    }

    /// Nothing is owed: the thread leaves, and the next wait is the shortest again.
    pub(crate) fn cancel(&self) {
        let mut state = self.lock();
        state.is_wanted = false;
        state.waits_begun = 0;
        state.cancels = state.cancels.wrapping_add(1);
        drop(state);
        self.changed.notify_all();
    }

    /// Ends the thread and every later start: the app is gone.
    pub(crate) fn stop(&self) {
        self.lock().is_stopped = true;
        self.changed.notify_all();
    }

    /// Whether a wake is to come.
    pub(crate) fn is_waiting(&self) -> bool {
        let state = self.lock();
        state.has_thread && state.is_wanted
    }

    /// The thread's life. A panic comes from the host's wake hook; the wake is queued then, or the
    /// queue sends the `clear` again when it next runs.
    fn run(&self, wake: &UiSender<ClearAgain>) {
        let woken = catch_unwind(AssertUnwindSafe(|| {
            while self.wait() {
                if matches!(wake.send(ClearAgain), Err(UiSendError::Full(_))) {
                    self.lock().is_wanted = true;
                }
            }
        }));
        if let Err(panic) = woken {
            drop_panic_payload(panic);
            self.lock().has_thread = false;
        }
        #[cfg(test)]
        self.changed.notify_all();
    }

    /// Waits until a wake is due, and says that it is. False when none is wanted: the thread counts
    /// as gone from here on.
    fn wait(&self) -> bool {
        let mut state = self.lock();
        while state.is_wanted && !state.is_stopped {
            let cancels = state.cancels;
            let wait_ms = wait_ms(state.waits_begun);
            state.waits_begun = state.waits_begun.saturating_add(1);
            state = self.wait_once(state, wait_ms, cancels);
            if state.is_waited_for(cancels) {
                state.is_wanted = false;
                return true;
            }
        }
        state.has_thread = false;
        false
    }

    /// Lets `wait_ms` go by, or less when the wait is not wanted any more.
    fn wait_once<'a>(
        &'a self,
        state: MutexGuard<'a, TimerState>,
        wait_ms: u32,
        cancels: u32,
    ) -> MutexGuard<'a, TimerState> {
        #[cfg(test)]
        if state.fake.is_some() {
            return self.fake_wait(state, wait_ms, cancels);
        }
        #[cfg(test)]
        let wait_ms = state.real_wait_ms.unwrap_or(wait_ms);
        let time = Duration::from_millis(wait_ms.into());
        self.changed
            .wait_timeout_while(state, time, |state| state.is_waited_for(cancels))
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }
}

/// The wait after `begun` earlier ones: each is twice the one before, up to the longest.
fn wait_ms(begun: u32) -> u32 {
    let factor = 1_u32.checked_shl(begun).unwrap_or(u32::MAX);
    FIRST_CLEAR_RETRY_MS
        .saturating_mul(factor)
        .min(MAX_CLEAR_RETRY_MS)
}
