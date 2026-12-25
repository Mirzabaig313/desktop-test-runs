//! The tick thread, `framebind-demo-tick`: one event each second while the app listens.
//!
//! The thread leaves, and a listen looks for it, under the same lock, so a listen either finds a
//! thread that serves it or starts one, and there is one at most. Each listen has a number, by
//! which the thread sees that its listener is another one and starts the count over.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, MutexGuard, PoisonError};
use std::thread;

use framebind_core::plugin::HalfEvents;
use framebind_text::unwind::drop_panic_payload;

use super::shared::{Shared, State};
use super::{TICK, TICK_INTERVAL_MS, write_tick};

const TICK_THREAD: &str = "framebind-demo-tick";

#[derive(Default)]
pub(super) struct Ticks {
    /// The current listen's sender; `None` while the app does not listen.
    events: Option<HalfEvents>,
    /// The number of the newest listen.
    listen: u64,
    /// The tick thread runs, or is about to.
    has_thread: bool,
    /// The thread is sending a tick, with the lock free.
    is_sending: bool,
}

impl Ticks {
    pub(super) fn is_listened_to(&self) -> bool {
        self.events.is_some()
    }

    fn is_current(&self, listen: u64) -> bool {
        self.is_listened_to() && self.listen == listen
    }
}

impl Shared {
    /// Sends ticks on `events` from now on, counted from 0, in place of any before.
    pub(super) fn start_ticks(self: &Arc<Shared>, events: HalfEvents) {
        let mut state = self.wait_until_sent();
        state.ticks.listen += 1;
        let replaced = state.ticks.events.replace(events);
        let finds_thread = std::mem::replace(&mut state.ticks.has_thread, true);
        drop(state);
        drop(replaced);
        self.changed.notify_all();
        if finds_thread {
            return;
        }
        let shared = Arc::clone(self);
        let started = thread::Builder::new()
            .name(TICK_THREAD.to_owned())
            .spawn(move || shared.run_tick_thread());
        if started.is_err() {
            // The OS refused the thread: this listen gets no tick, and the next one tries again.
            self.lock().ticks.has_thread = false;
        }
    }

    /// Ends the ticks and wakes the thread to its end. No tick goes out after this returns.
    pub(super) fn end_ticks(&self) {
        let ended = self.wait_until_sent().ticks.events.take();
        drop(ended);
        self.changed.notify_all();
    }

    /// Ends the ticks as `end_ticks` does, but waits for none that is being sent.
    pub(super) fn abandon_ticks(&self) {
        let ended = self.lock().ticks.events.take();
        drop(ended);
        self.changed.notify_all();
    }

    /// The lock, once no tick is being sent: that send is a push to the host's queue.
    fn wait_until_sent(&self) -> MutexGuard<'_, State> {
        let state = self.lock();
        #[cfg(test)]
        state.fake.tell_if_waiting(state.ticks.is_sending);
        self.changed
            .wait_while(state, |state| state.ticks.is_sending)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The thread's life. A panic in the host's end of an event starts the count over.
    fn run_tick_thread(&self) {
        #[cfg(test)]
        self.note_tick_thread(true);
        while let Err(panic) = catch_unwind(AssertUnwindSafe(|| self.tick_until_unheard())) {
            drop_panic_payload(panic);
        }
        #[cfg(test)]
        self.note_tick_thread(false);
    }

    /// Ticks for one listener after the other, until there is none.
    fn tick_until_unheard(&self) {
        while let Some((listen, events)) = self.current_listener() {
            let mut seconds = 0;
            while self.wait_for_tick(listen) {
                seconds += 1;
                let _sending = Sending(self);
                events.emit(TICK, write_tick(seconds));
            }
            #[cfg(test)]
            self.park_between_listeners();
        }
    }

    /// The listener to tick for. With none, the thread counts as gone from here on.
    fn current_listener(&self) -> Option<(u64, HalfEvents)> {
        let mut state = self.lock();
        let events = state.ticks.events.clone();
        state.ticks.has_thread = events.is_some();
        events.map(|events| (state.ticks.listen, events))
    }

    /// Waits for the next tick of listen number `listen`, which then counts as being sent. False
    /// once that listen ended.
    fn wait_for_tick(&self, listen: u64) -> bool {
        let state = self.lock();
        let (mut state, is_due) = self.wait_millis(state, TICK_INTERVAL_MS, |state| {
            !state.ticks.is_current(listen)
        });
        state.ticks.is_sending = is_due;
        is_due
    }
}

/// Marks the tick sent when it drops, by a panic in the host's end too.
struct Sending<'a>(&'a Shared);

impl Drop for Sending<'_> {
    fn drop(&mut self) {
        self.0.lock().ticks.is_sending = false;
        self.0.changed.notify_all();
    }
}
