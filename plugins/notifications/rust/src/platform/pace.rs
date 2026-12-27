//! The pace thread, `framebind-notice-pace`: it answers each show `MIN_SHOW_INTERVAL_MS` after its
//! post, and makes the removals that no call makes: one that failed before, the second of one that
//! was only asked for, that of a post which landed after its removal, and the last try at the
//! close.
//!
//! It is started when there is work and none runs, and leaves when there is none. It leaves, and
//! new work looks for it, under the same lock, so no work is stranded and there is one at most.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{HalfReply, PluginError};
use framebind_text::unwind::drop_panic_payload;

use super::debts::every_id;
use super::reply::post_reply;
use super::shared::{Shared, State};
use super::{NoticeSurface, PostAnswer};
use crate::{MIN_SHOW_INTERVAL_MS, NotificationId};

const PACE_THREAD: &str = "framebind-notice-pace";

/// The answer of a show that the system took.
pub(super) struct Held {
    id: NotificationId,
    pub(super) reply: HalfReply,
    due: Duration,
}

impl Held {
    fn answer(self) {
        self.reply.send(Ok(post_reply(PostAnswer::Taken)));
    }
}

/// What the thread does next.
enum Task {
    Answer(Held),
    Remove,
}

impl State {
    /// Whether the thread has something to do, now or later.
    fn has_paced_work(&self) -> bool {
        !self.held.is_empty() || self.debts.next_at().is_some()
    }

    /// Whether the thread may use the surface. At the close it does so beside any call, which can
    /// take longer than the app has.
    fn may_remove(&self) -> bool {
        !self.has_turn || self.is_closed
    }

    /// Takes the held answer whose time has come.
    fn take_due_answer(&mut self, now: Duration) -> Option<Held> {
        let at = self.held.iter().position(|held| held.due <= now)?;
        Some(self.held.swap_remove(at))
    }
}

impl<S: NoticeSurface> Shared<S> {
    /// Answers `reply` once the interval after the post has passed. An answer still held for the id
    /// goes out now: an app's half has one show on its way, so only another crate that writes to
    /// the channel gets here, and the bound of one for each id holds.
    pub(super) fn answer_after_interval(self: &Arc<Self>, id: NotificationId, reply: HalfReply) {
        let mut state = self.lock();
        if state.is_closed {
            drop(state);
            return reply.send(Err(PluginError::HostGone));
        }
        let interval = Duration::from_millis(MIN_SHOW_INTERVAL_MS.into());
        let due = state.clock.now() + interval;
        let at = state.held.iter().position(|held| held.id == id);
        let replaced = at.map(|at| state.held.swap_remove(at));
        state.held.push(Held { id, reply, due });
        drop(state);
        if let Some(replaced) = replaced {
            replaced.answer();
        }
        self.wake_pace_thread();
    }

    /// Has the thread look at its work, if there is any, and starts it when none runs. When the OS
    /// refuses it, the held answers go out now, and what is owed waits for the next call that comes
    /// here.
    pub(super) fn wake_pace_thread(self: &Arc<Self>) {
        let mut state = self.lock();
        let is_needed = !state.has_pace_thread && state.has_paced_work();
        state.has_pace_thread |= is_needed;
        drop(state);
        self.changed.notify_all();
        if is_needed && !self.start_pace_thread() {
            let mut state = self.lock();
            state.has_pace_thread = false;
            let held = std::mem::take(&mut state.held);
            drop(state);
            self.changed.notify_all();
            for held in held {
                held.answer();
            }
        }
    }

    fn start_pace_thread(self: &Arc<Self>) -> bool {
        #[cfg(test)]
        if self.refuses_thread() {
            return false;
        }
        let shared = Arc::clone(self);
        let thread = thread::Builder::new().name(PACE_THREAD.to_owned());
        thread.spawn(move || run_pace_thread(shared)).is_ok()
    }

    fn work_until_idle(self: &Arc<Self>) {
        while let Some(task) = self.next_task() {
            match task {
                Task::Answer(held) => held.answer(),
                Task::Remove => {
                    let _removing = PaceRemoval(self);
                    // What fails has a time for its next try.
                    let _still_owed = self.settle(&every_id());
                }
            }
        }
    }

    /// Waits for the next piece of work. With none left, the thread counts as gone from here on.
    fn next_task(&self) -> Option<Task> {
        let mut state = self.lock();
        loop {
            let now = state.clock.now();
            if let Some(held) = state.take_due_answer(now) {
                return Some(Task::Answer(held));
            }
            let may_remove = state.may_remove();
            if may_remove && state.debts.take_due(now) {
                state.is_pace_removing = true;
                return Some(Task::Remove);
            }
            if !state.has_paced_work() {
                state.has_pace_thread = false;
                #[cfg(test)]
                self.seen.notify_all();
                return None;
            }
            // The end of a call that is in the way is told of.
            let removal_at = state.debts.next_at().filter(|_| may_remove);
            let answers = state.held.iter().map(|held| held.due);
            let end = answers.chain(removal_at).min();
            state = self.wait_until(state, end);
        }
    }
}

/// The thread's life. A panic in the host's end of an answer ends that piece of work only. The
/// thread may hold the last share of the surface, whose drop is caught too.
fn run_pace_thread<S: NoticeSurface>(shared: Arc<Shared<S>>) {
    while let Err(panic) = catch_unwind(AssertUnwindSafe(|| shared.work_until_idle())) {
        drop_panic_payload(panic);
    }
    if let Err(panic) = catch_unwind(AssertUnwindSafe(move || drop(shared))) {
        drop_panic_payload(panic);
    }
}

/// The thread's use of the surface, given back when it drops.
struct PaceRemoval<'a, S: NoticeSurface>(&'a Shared<S>);

impl<S: NoticeSurface> Drop for PaceRemoval<'_, S> {
    fn drop(&mut self) {
        self.0.lock().is_pace_removing = false;
        self.0.changed.notify_all();
        #[cfg(test)]
        self.0.seen.notify_all();
    }
}
