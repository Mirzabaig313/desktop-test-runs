//! The pace thread, `framebind-live-pace`: it answers each show `MIN_UPDATE_INTERVAL_MS` after its
//! post, and makes the removals that no call makes: of a late post, of a live update that went
//! stale, one that failed before, the second of one that was only asked for, and of what is on
//! screen at the close.
//!
//! It is started when there is work and none runs, and leaves when there is none. It leaves, and
//! new work looks for it, under the same lock, so no work is stranded and there is one at most.
//!
//! When the half closes while the thread is in a removal, which can hang, the thread
//! `framebind-live-close` makes the close's removal beside it, and ends.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use framebind_core::plugin::HalfReply;
use framebind_text::unwind::drop_panic_payload;

use super::reply::show_reply;
use super::shared::{Posted, Shared};
use super::{LiveSurface, ShowReply};
use crate::MIN_UPDATE_INTERVAL_MS;
use crate::limits::FIRST_END_RETRY_MS;

const PACE_THREAD: &str = "framebind-live-pace";
const CLOSE_THREAD: &str = "framebind-live-close";

pub(super) struct Pace {
    /// The shows that wait for their interval: at most one of each slot.
    pub(super) held: Vec<Held>,
    /// The thread runs, or is about to.
    pub(super) has_thread: bool,
    /// A removal waits for the thread.
    pub(super) is_removal_due: bool,
    /// The thread uses the surface.
    pub(super) is_removing: bool,
    /// The close thread uses it, or is about to.
    pub(super) is_close_removing: bool,
    /// When a removal that failed is made again.
    pub(super) retry_at: Option<Duration>,
    /// The wait after the next failure.
    pub(super) retry_wait_ms: u32,
}

impl Default for Pace {
    fn default() -> Pace {
        Pace {
            held: Vec::new(),
            has_thread: false,
            is_removal_due: false,
            is_removing: false,
            is_close_removing: false,
            retry_at: None,
            retry_wait_ms: FIRST_END_RETRY_MS,
        }
    }
}

impl Pace {
    /// Whether a removal is made or waits for a thread.
    pub(super) fn is_busy(&self) -> bool {
        self.is_removing || self.is_close_removing || self.is_removal_due
    }
}

/// The answer of a show that was posted.
pub(super) struct Held {
    slot: usize,
    /// Its live update's own number.
    pub(super) number: u64,
    pub(super) reply: HalfReply,
    outcome: ShowReply,
    due: Duration,
}

impl Held {
    pub(super) fn answer(self) {
        self.reply.send(Ok(show_reply(self.outcome)));
    }
}

/// What the thread does next.
enum Work {
    Answer(Held),
    Remove,
}

impl<S: LiveSurface> Shared<S> {
    /// Answers `reply` once the interval after the post has passed. An answer still held for the
    /// slot goes out now: an app's half has one show of a live update in flight, so only another
    /// crate that writes to the channel gets here, and the bound of one per slot holds.
    pub(super) fn answer_after_interval(self: &Arc<Self>, posted: Posted, reply: HalfReply) {
        let mut state = self.lock();
        let interval = Duration::from_millis(MIN_UPDATE_INTERVAL_MS.into());
        let held = Held {
            slot: posted.slot,
            number: posted.number,
            reply,
            outcome: posted.reply,
            due: state.clock.now() + interval,
        };
        if state.is_closed {
            drop(state);
            // The host dropped the call's answer at its close.
            return held.answer();
        }
        let mut others = state.pace.held.iter();
        let at = others.position(|other| other.slot == held.slot);
        let replaced = at.map(|at| state.pace.held.swap_remove(at));
        state.pace.held.push(held);
        drop(state);
        if let Some(replaced) = replaced {
            replaced.answer();
        }
        self.wake_pace_thread();
    }

    /// Has the thread look at its work, and starts it when none runs. When the OS refuses it, the
    /// held answers go out now, and what it would remove stays until the next call, or the next
    /// run's first one.
    pub(super) fn wake_pace_thread(self: &Arc<Self>) {
        let had_thread = std::mem::replace(&mut self.lock().pace.has_thread, true);
        self.changed.notify_all();
        if had_thread {
            return;
        }
        #[cfg(test)]
        if self.lock().seams.refuses_thread {
            return self.give_up_pace_thread();
        }
        let shared = Arc::clone(self);
        let started = thread::Builder::new()
            .name(PACE_THREAD.to_owned())
            .spawn(move || run_pace_thread(shared));
        if started.is_err() {
            self.give_up_pace_thread();
        }
    }

    /// Has a thread of its own make the close's removal. When the OS refuses it, the pace thread makes
    /// it once it is back.
    pub(super) fn start_close_thread(self: &Arc<Self>) {
        let shared = Arc::clone(self);
        let body = move || {
            let removing = CloseRemoval(&shared);
            // It was the last try.
            let _still_owed = shared.settle_removals();
            drop(removing);
            // The last share of the surface can be this one, and its drop is the surface's code.
            drop(shared);
        };
        #[cfg(test)]
        if self.lock().seams.refuses_thread {
            drop(CloseRemoval(self));
            return;
        }
        let started = thread::Builder::new()
            .name(CLOSE_THREAD.to_owned())
            .spawn(move || {
                if let Err(panic) = catch_unwind(AssertUnwindSafe(body)) {
                    drop_panic_payload(panic);
                }
            });
        if started.is_err() {
            drop(CloseRemoval(self));
        }
    }

    fn give_up_pace_thread(&self) {
        let pace = std::mem::take(&mut self.lock().pace);
        self.changed.notify_all();
        for held in pace.held {
            held.answer();
        }
    }

    fn work_until_idle(self: &Arc<Self>) {
        while let Some(work) = self.next_work() {
            match work {
                Work::Answer(held) => held.answer(),
                Work::Remove => {
                    let _removing = Removing(self);
                    // What fails has its time for the next try.
                    let _still_owed = self.settle_removals();
                }
            }
        }
    }

    /// Waits for the next piece of work. With none left, the thread counts as gone from here on.
    fn next_work(&self) -> Option<Work> {
        let mut state = self.lock();
        loop {
            let now = state.clock.now();
            // At the close a call that is stuck does not keep the other slots on screen.
            let may_remove = !state.is_in_call || state.is_closed;
            if may_remove && state.take_due_removals(now) {
                state.pace.is_removing = true;
                return Some(Work::Remove);
            }
            let held = &state.pace.held;
            let next = (0..held.len()).min_by_key(|at| held[*at].due);
            let answer_at = next.map(|at| held[at].due);
            if let Some(at) = next
                && held[at].due <= now
            {
                return Some(Work::Answer(state.pace.held.swap_remove(at)));
            }
            let removal_at = state.next_removal_at();
            if answer_at.is_none() && removal_at.is_none() {
                state.pace.has_thread = false;
                #[cfg(test)]
                self.seen.notify_all();
                return None;
            }
            // The end of a call that is in the way is told of.
            let removal_at = removal_at.filter(|_| may_remove);
            let end = answer_at.into_iter().chain(removal_at).min();
            state = self.wait_until(state, end);
        }
    }
}

/// The thread's life. A panic in the surface or in the host's end of an answer ends that piece of
/// work only. The thread may hold the last share of the surface, whose drop is caught too.
fn run_pace_thread<S: LiveSurface>(shared: Arc<Shared<S>>) {
    while let Err(panic) = catch_unwind(AssertUnwindSafe(|| shared.work_until_idle())) {
        drop_panic_payload(panic);
    }
    if let Err(panic) = catch_unwind(AssertUnwindSafe(move || drop(shared))) {
        drop_panic_payload(panic);
    }
}

/// The thread's use of the surface, given back when it drops, by a panic of the surface's too.
struct Removing<'a, S: LiveSurface>(&'a Shared<S>);

impl<S: LiveSurface> Drop for Removing<'_, S> {
    fn drop(&mut self) {
        self.0.lock().pace.is_removing = false;
        #[cfg(test)]
        self.0.seen.notify_all();
        self.0.changed.notify_all();
    }
}

/// The close thread's use of the surface, given back when it drops, by a panic of the surface's too.
struct CloseRemoval<'a, S: LiveSurface>(&'a Shared<S>);

impl<S: LiveSurface> Drop for CloseRemoval<'_, S> {
    fn drop(&mut self) {
        self.0.lock().pace.is_close_removing = false;
        #[cfg(test)]
        self.0.seen.notify_all();
        self.0.changed.notify_all();
    }
}
