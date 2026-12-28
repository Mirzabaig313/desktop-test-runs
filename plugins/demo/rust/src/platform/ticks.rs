//! The tick thread: one event each second while the app listens.
//!
//! The thread gives itself up, and `start_ticks` looks for it, under the same lock. So there is at
//! most one, and every listener is served. Each listen has a number, which tells the thread to
//! count from 0 for a new listener.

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
    /// `None` while the app does not listen.
    events: Option<HalfEvents>,
    listen: u64,
    /// The tick thread runs, or is about to.
    has_thread: bool,
    /// A tick is being sent, with the lock free.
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
    /// Sends ticks on `events`, counted from 0. They replace any earlier listener's.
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
            // This listen gets no tick. The next one tries again.
            self.lock().ticks.has_thread = false;
        }
    }

    /// Ends the ticks and the thread. No tick goes out after this returns.
    pub(super) fn end_ticks(&self) {
        let ended = self.wait_until_sent().ticks.events.take();
        drop(ended);
        self.changed.notify_all();
    }

    /// Like [`end_ticks`](Shared::end_ticks), but does not wait for a tick being sent.
    pub(super) fn abandon_ticks(&self) {
        let ended = self.lock().ticks.events.take();
        drop(ended);
        self.changed.notify_all();
    }

    /// The lock, once no tick is being sent. Sending only pushes to the host's queue, so the wait
    /// is short.
    fn wait_until_sent(&self) -> MutexGuard<'_, State> {
        let state = self.lock();
        #[cfg(test)]
        state.fake.tell_if_waiting(state.ticks.is_sending);
        self.changed
            .wait_while(state, |state| state.ticks.is_sending)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// A panic while an event is sent starts the count over.
    fn run_tick_thread(&self) {
        #[cfg(test)]
        self.note_tick_thread(true);
        while let Err(panic) = catch_unwind(AssertUnwindSafe(|| self.tick_until_unheard())) {
            drop_panic_payload(panic);
        }
        #[cfg(test)]
        self.note_tick_thread(false);
    }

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

    /// Waits for the next tick of `listen` and marks it as being sent. False once that listen
    /// ended.
    fn wait_for_tick(&self, listen: u64) -> bool {
        let state = self.lock();
        let (mut state, is_due) = self.wait_millis(state, TICK_INTERVAL_MS, |state| {
            !state.ticks.is_current(listen)
        });
        state.ticks.is_sending = is_due;
        is_due
    }
}

/// Marks the tick as sent when it drops, also after a panic.
struct Sending<'a>(&'a Shared);

impl Drop for Sending<'_> {
    fn drop(&mut self) {
        self.0.lock().ticks.is_sending = false;
        self.0.changed.notify_all();
    }
}
