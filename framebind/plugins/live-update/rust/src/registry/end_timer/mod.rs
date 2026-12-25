//! The thread `framebind-live-ends`: it waits before the ends that a full queue refused are sent
//! again, and then wakes the plugin.
//!
//! It is one-shot: it is started when an end is owed and none runs, waits once, sends one
//! [`Wake::SendOwed`] and leaves. It is no frame timer, so it works while the app is in the
//! background, and it holds the app weakly, through the `UiSender`.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::{UiSendError, UiSender};
use framebind_text::unwind::drop_panic_payload;

use super::Wake;
use crate::limits::{FIRST_END_RETRY_MS, MAX_END_RETRY_MS};

#[cfg(test)]
mod fake_wait;

const END_THREAD: &str = "framebind-live-ends";

/// The wait of the ends that are owed. One lock guards it, and no other code runs under it.
pub(crate) struct EndTimer {
    state: Mutex<TimerState>,
    /// Told of a stop, and in tests of every change.
    changed: Condvar,
}

struct TimerState {
    has_thread: bool,
    /// A start found the thread running: it waits once more after its wake.
    is_wanted_again: bool,
    /// The app is gone.
    is_stopped: bool,
    next_wait_ms: u32,
    #[cfg(test)]
    fake: Option<fake_wait::FakeWait>,
}

impl EndTimer {
    pub(crate) fn new() -> Arc<EndTimer> {
        Arc::new(EndTimer {
            state: Mutex::new(TimerState {
                has_thread: false,
                is_wanted_again: false,
                is_stopped: false,
                next_wait_ms: FIRST_END_RETRY_MS,
                #[cfg(test)]
                fake: None,
            }),
            changed: Condvar::new(),
        })
    }

    /// A poisoned lock is taken over: only this module's own reads and writes run under it.
    fn lock(&self) -> MutexGuard<'_, TimerState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has `wake` sent after the next wait. When the OS refuses the thread, nothing is sent: what
    /// is owed goes out when the plugin next runs.
    pub(crate) fn start(self: &Arc<Self>, wake: &UiSender<Wake>) {
        let mut state = self.lock();
        if state.is_stopped {
            return;
        }
        if state.has_thread {
            state.is_wanted_again = true;
            return;
        }
        state.has_thread = true;
        drop(state);
        let (timer, wake) = (Arc::clone(self), wake.clone());
        let started = thread::Builder::new()
            .name(END_THREAD.to_owned())
            .spawn(move || timer.run(&wake));
        if started.is_err() {
            self.lock().has_thread = false;
        }
    }

    /// Nothing is owed: the next wait is the shortest again.
    pub(crate) fn reset(&self) {
        self.lock().next_wait_ms = FIRST_END_RETRY_MS;
    }

    /// Ends the thread and every later start: the app is gone.
    pub(crate) fn stop(&self) {
        self.lock().is_stopped = true;
        self.changed.notify_all();
    }

    /// The thread's life. A panic comes from the host's wake hook; the wake is queued then, or the
    /// next start sends another.
    fn run(&self, wake: &UiSender<Wake>) {
        let woken = catch_unwind(AssertUnwindSafe(|| {
            while self.wait() {
                let is_full = matches!(wake.send(Wake::SendOwed), Err(UiSendError::Full(_)));
                if !self.goes_on(is_full) {
                    return;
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

    /// Whether the thread waits once more. If not, it counts as gone from here on.
    fn goes_on(&self, is_full: bool) -> bool {
        let mut state = self.lock();
        state.has_thread = is_full || state.is_wanted_again;
        state.has_thread
    }

    /// Waits for the next wait's time, which doubles up to its bound. False once stopped.
    fn wait(&self) -> bool {
        let mut state = self.lock();
        let wait_ms = state.next_wait_ms;
        state.next_wait_ms = wait_ms.saturating_mul(2).min(MAX_END_RETRY_MS);
        #[cfg(test)]
        if state.fake.is_some() {
            state = self.fake_wait(state, wait_ms);
            return Self::leave_wait(&mut state);
        }
        let time = Duration::from_millis(wait_ms.into());
        let waited = self
            .changed
            .wait_timeout_while(state, time, |state| !state.is_stopped);
        Self::leave_wait(&mut waited.unwrap_or_else(PoisonError::into_inner).0)
    }

    fn leave_wait(state: &mut TimerState) -> bool {
        // A start from here on is not covered by the wake that follows.
        state.is_wanted_again = false;
        if state.is_stopped {
            state.has_thread = false;
        }
        !state.is_stopped
    }
}
