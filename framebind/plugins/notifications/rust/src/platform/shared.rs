//! What the engine's calls, its hooks and its threads share, and what each call of the app does to
//! the surface.
//!
//! One lock guards the state, and one condition variable tells of every change. The lock is held
//! only to read or change the state: the surface's methods, a call's answer and the drop of
//! either's values run with it free. The state holds no text.
//!
//! **One call at a time.** A call takes its turn ([`Turn`]) before it uses the surface, and so does
//! the pace thread, but at the close. The calls come in the order the app made them, so a clear
//! behind a show removes it, and a show behind a clear finds what was asked before it answered.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_core::plugin::{HALF_FAILED_CODE, HalfReply, PluginError, Zeroizing};

use super::clock::Clock;
use super::debts::Debts;
use super::pace::Held;
use super::request::{read_schedule, read_show};
use super::surface::Landing;
use super::work::{Job, Work};
use super::{LatePost, NoticeSurface, PostAnswer, Removal, SurfaceError, SystemAbilities};
use crate::NotificationId;
use crate::limits::MAX_CLOSE_REMOVAL_MS;

pub(super) struct Shared<S> {
    pub(super) surface: S,
    state: Mutex<State>,
    /// Told of every change of `state` that a wait looks for.
    pub(super) changed: Condvar,
    /// Told of what only a test waits for.
    #[cfg(test)]
    pub(super) seen: Condvar,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) debts: Debts,
    /// The answers that wait for their interval, at most one for each id.
    pub(super) held: Vec<Held>,
    /// A call has its turn.
    pub(super) has_turn: bool,
    /// The pace thread removes.
    pub(super) is_pace_removing: bool,
    /// The pace thread runs, or is about to.
    pub(super) has_pace_thread: bool,
    /// The methods of the surface that run.
    pub(super) jobs: Vec<Job>,
    pub(super) last_job: u64,
    pub(super) is_closed: bool,
    pub(super) clock: Clock,
    #[cfg(test)]
    pub(super) seams: super::seams::Seams,
}

/// A show or a schedule that was read.
pub(super) struct Request {
    pub(super) id: NotificationId,
    pub(super) after_ms: Option<u32>,
    /// The message, which holds the texts and wipes itself.
    pub(super) payload: Zeroizing<Vec<u8>>,
}

/// What became of a [`Request`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Posted {
    Answered(PostAnswer),
    NotOnThisSystem,
}

impl State {
    /// Whether the pace thread removes, or is about to.
    fn is_removing(&self) -> bool {
        self.is_pace_removing || self.debts.is_due()
    }
}

/// What the app reads of a surface's error.
pub(super) fn to_plugin_error(error: SurfaceError) -> PluginError {
    match error {
        SurfaceError::Unavailable => PluginError::Missing,
        SurfaceError::Failed => PluginError::Plugin {
            code: HALF_FAILED_CODE,
            message: error.to_string(),
        },
    }
}

impl<S: NoticeSurface> Shared<S> {
    pub(super) fn new(surface: S) -> Shared<S> {
        Shared {
            surface,
            state: Mutex::default(),
            changed: Condvar::new(),
            #[cfg(test)]
            seen: Condvar::new(),
        }
    }

    /// A poisoned lock is taken over: no code of a surface's or a host's runs under it, so the
    /// state is whole.
    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until the surface is free, and takes it for a call.
    ///
    /// # Errors
    ///
    /// `PluginError::HostGone` once closed.
    pub(super) fn take_turn(&self) -> Result<Turn<'_, S>, PluginError> {
        let is_taken =
            |state: &mut State| !state.is_closed && (state.has_turn || state.is_pace_removing);
        let mut state = self
            .changed
            .wait_while(self.lock(), is_taken)
            .unwrap_or_else(PoisonError::into_inner);
        if state.is_closed {
            return Err(PluginError::HostGone);
        }
        state.has_turn = true;
        Ok(Turn(self))
    }

    /// Removes what `ids` have on screen and scheduled, for a call of the app.
    ///
    /// # Errors
    ///
    /// What the first failure of the surface is to the app. The engine makes the removal again by
    /// itself. `PluginError::HostGone` once closed; the pace thread then makes it.
    pub(super) fn remove(self: &Arc<Self>, ids: &[NotificationId]) -> Result<(), PluginError> {
        // Before the turn, which the close takes away.
        self.lock().debts.begin_removal(ids);
        let turn = self.take_turn();
        if turn.is_err() {
            self.lock().debts.hurry();
            self.wake_pace_thread();
        }
        let _turn = turn?;
        self.settle(ids).map_err(to_plugin_error)
    }

    /// The app removes `ids` in a call that never runs, since the host closed: the close makes it.
    pub(super) fn note_removal(&self, ids: &[NotificationId]) {
        self.lock().debts.begin_removal(ids);
    }

    /// Makes the removals that `ids` owe. What fails stays owed, with a time for the next try.
    ///
    /// What is scheduled goes first: one that came on screen between the two is there for the
    /// second. Each of the two is made whatever became of the other. Once closed, what is on screen
    /// goes before both too: the app can end while the system still looks for what is scheduled.
    pub(super) fn settle(self: &Arc<Self>, ids: &[NotificationId]) -> Result<(), SurfaceError> {
        let state = self.lock();
        let is_closed = state.is_closed;
        let owed = state.debts.owed(ids);
        drop(state);
        let Some(owed) = owed else { return Ok(()) };
        let scheduled = owed.scheduled();
        if is_closed && !scheduled.is_empty() {
            // The one behind the scheduled ones says what became of it.
            let _made_again = self.remove_shown(owed.shown());
        }
        let unscheduled = if scheduled.is_empty() {
            Ok(())
        } else {
            self.on_surface(Work::Removal, move |surface, _| {
                surface.remove_scheduled(&scheduled)
            })
        };
        let removed = self.remove_shown(owed.shown());
        let mut state = self.lock();
        let now = state.clock.now();
        state
            .debts
            .file(&owed, unscheduled.is_ok(), removed.ok(), now);
        if !state.is_closed {
            state.debts.plan_retry(now);
        }
        drop(state);
        self.wake_pace_thread();
        unscheduled.and(removed.map(drop))
    }

    /// `Done` for no id at all.
    fn remove_shown(self: &Arc<Self>, ids: Vec<NotificationId>) -> Result<Removal, SurfaceError> {
        if ids.is_empty() {
            return Ok(Removal::Done);
        }
        self.on_surface(Work::Removal, move |surface, _| surface.remove_shown(&ids))
    }

    /// Waits until nothing is owed for `id`, the second removals of it made too, so that no removal
    /// is ahead of what comes next under it, and nothing older can come on top of that. It takes a
    /// second at most, and the time that the removals take.
    ///
    /// # Errors
    ///
    /// A removal failed, or the engine closed.
    fn settle_for_good(self: &Arc<Self>, id: NotificationId) -> Result<(), PluginError> {
        loop {
            self.settle(&[id]).map_err(to_plugin_error)?;
            let mut state = self.lock();
            let Some(second_at) = state.debts.second_at(id) else {
                return Ok(());
            };
            while !state.is_closed && state.clock.now() < second_at {
                #[cfg(test)]
                {
                    state.seams.awaits_second = true;
                }
                state = self.wait_until(state, Some(second_at));
            }
            if state.is_closed {
                return Err(PluginError::HostGone);
            }
            state.debts.begin_second(id);
        }
    }

    /// What the system can do.
    pub(super) fn abilities(self: &Arc<Self>) -> Result<SystemAbilities, SurfaceError> {
        self.on_surface(Work::Other, |surface, _| Ok(surface.abilities()))
    }

    /// Hands a show or a schedule to the surface.
    ///
    /// # Errors
    ///
    /// The call's answer. Nothing is known to be posted.
    pub(super) fn post(
        self: &Arc<Self>,
        request: Request,
        reply: &HalfReply,
    ) -> Result<Posted, PluginError> {
        let _turn = self.take_turn()?;
        let id = request.id;
        let is_schedule = request.after_ms.is_some();
        // The system is asked only where the answer decides something: it can cost a trip to the
        // main thread.
        if is_schedule || self.lock().debts.can_be_overtaken(id) {
            let can_schedule =
                self.on_surface(Work::Other, |surface, _| Ok(surface.can_schedule()));
            if can_schedule.map_err(to_plugin_error)? {
                // For a schedule: a removal that is owed would take away what it shows. For a show:
                // what was removed can still come, and would come on top of it.
                self.settle_for_good(id)?;
            } else if is_schedule {
                return Ok(Posted::NotOnThisSystem);
            }
        }
        if reply.is_cancelled() {
            return Err(PluginError::Cancelled);
        }
        let answer = self.hand_over(request)?.map_err(to_plugin_error)?;
        Ok(Posted::Answered(answer))
    }

    /// Has the surface post `request` on a thread of the engine's.
    fn hand_over(
        self: &Arc<Self>,
        request: Request,
    ) -> Result<Result<PostAnswer, SurfaceError>, PluginError> {
        let id = request.id;
        let is_show = request.after_ms.is_none();
        let mut state = self.lock();
        if state.is_closed {
            return Err(PluginError::HostGone);
        }
        let Some(removals) = state.debts.begin_post(id, is_show) else {
            // What that post shows could come on top of this one.
            return Ok(Err(SurfaceError::Failed));
        };
        drop(state);
        let post = Post {
            shared: Arc::clone(self),
            id,
            removals,
        };
        let held = Arc::new(HeldId(post.clone()));
        let late = LatePost::new(LateShare(Arc::clone(&held)));
        // This thread has a share of the texts until the surface returned, so they are wiped here,
        // before the answer, unless the surface hangs.
        let request = Arc::new(request);
        let for_surface = Arc::clone(&request);
        let answer = self.on_surface(Work::Post, move |surface, job| {
            let answered = AnsweredPost(&held.0);
            let answer = held.0.make(surface, &for_surface, late, job);
            drop(answered);
            answer
        });
        if is_show && answer == Ok(PostAnswer::Taken) {
            let mut state = self.lock();
            let now = state.clock.now();
            state.debts.show_taken(id, post.removals, now);
            drop(state);
            self.wake_pace_thread();
        }
        Ok(answer)
    }

    /// Drops the held answers, and has the pace thread make once more what is owed. Waits for
    /// nothing.
    pub(super) fn begin_close(self: &Arc<Self>) {
        let mut state = self.lock();
        if state.is_closed {
            return;
        }
        state.is_closed = true;
        let held = std::mem::take(&mut state.held);
        state.debts.begin_close();
        drop(state);
        self.changed.notify_all();
        for held in held {
            held.reply.send(Err(PluginError::HostGone));
        }
        self.wake_pace_thread();
    }

    /// Waits for the removals that are owed, at most `MAX_CLOSE_REMOVAL_MS`; with none, not at all.
    pub(super) fn wait_for_removals(&self) {
        let mut state = self.lock();
        let end = state.clock.now() + Duration::from_millis(MAX_CLOSE_REMOVAL_MS.into());
        while state.is_removing() && state.clock.now() < end {
            #[cfg(test)]
            {
                state.seams.is_close_waiting = true;
            }
            state = self.wait_until(state, Some(end));
        }
    }

    /// Waits for one change of the state, or until `end`. It may return early.
    pub(super) fn wait_until<'a>(
        &'a self,
        state: MutexGuard<'a, State>,
        end: Option<Duration>,
    ) -> MutexGuard<'a, State> {
        #[cfg(test)]
        let state = self.note_wait(state);
        // A held clock tells of each new time itself.
        let end = end.filter(|_| state.clock.held.is_none());
        let Some(end) = end else {
            return self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        };
        let left = end.saturating_sub(state.clock.now());
        let waited = self.changed.wait_timeout(state, left);
        waited.unwrap_or_else(PoisonError::into_inner).0
    }
}

/// A call's use of the surface, given back when it drops.
pub(super) struct Turn<'a, S: NoticeSurface>(&'a Shared<S>);

impl<S: NoticeSurface> Drop for Turn<'_, S> {
    fn drop(&mut self) {
        self.0.lock().has_turn = false;
        self.0.changed.notify_all();
    }
}

/// A post on its way, and how many removals of its id came before it.
struct Post<S> {
    shared: Arc<Shared<S>>,
    id: NotificationId,
    removals: u64,
}

impl<S> Clone for Post<S> {
    fn clone(&self) -> Post<S> {
        Post {
            shared: Arc::clone(&self.shared),
            id: self.id,
            removals: self.removals,
        }
    }
}

impl<S: NoticeSurface> Post<S> {
    /// Hands the surface its content, without what this system could show on a locked screen. A
    /// show takes away first what its id has scheduled, which would come on top of it later.
    fn make(
        &self,
        surface: &S,
        request: &Request,
        late: LatePost,
        job: u64,
    ) -> Result<PostAnswer, SurfaceError> {
        let read = match request.after_ms {
            None => read_show(&request.payload),
            Some(_) => read_schedule(&request.payload),
        };
        // The call read it before.
        let post = read.map_err(|_| SurfaceError::Failed)?;
        let notification = post.notification.without_hidden_text();
        let Some(after_ms) = request.after_ms else {
            surface.remove_scheduled(&[self.id])?;
            if self.shared.is_given_up(job) {
                // The app was told that it failed, and can have cleared since.
                return Err(SurfaceError::Failed);
            }
            return surface.show(self.id, &notification, late);
        };
        surface.schedule(self.id, after_ms, &notification, late)
    }

    /// The system took it, or may have: it goes again when a removal of its id came meanwhile.
    fn has_landed(&self) {
        let has_to_go = self.shared.lock().debts.post_landed(self.id, self.removals);
        if has_to_go {
            self.shared.wake_pace_thread();
        }
    }
}

/// A post that the surface has. When this drops, by an answer or a panic, it may be on screen: a
/// removal can have come only while the surface hung, and then no answer proves that nothing is.
struct AnsweredPost<'a, S: NoticeSurface>(&'a Post<S>);

impl<S: NoticeSurface> Drop for AnsweredPost<'_, S> {
    fn drop(&mut self) {
        self.0.has_landed();
    }
}

/// The id of a post, which no other one is made under. The surface's call has a share, and its
/// [`LatePost`] another: the post is over with the later of the two.
struct HeldId<S: NoticeSurface>(Post<S>);

/// The share in the [`LatePost`].
struct LateShare<S: NoticeSurface>(Arc<HeldId<S>>);

impl<S: NoticeSurface> Landing for LateShare<S> {
    fn landed(&self) {
        self.0.0.has_landed();
    }
}

impl<S: NoticeSurface> Drop for HeldId<S> {
    fn drop(&mut self) {
        self.0.shared.lock().debts.end_post(self.0.id);
    }
}
