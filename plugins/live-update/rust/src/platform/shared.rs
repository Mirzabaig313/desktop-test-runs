//! What the engine's calls, its hooks and its pace thread share: which live update has which
//! slot, which slots owe a removal, and who uses the surface.
//!
//! One lock guards it all, and one condition variable tells of every change. The lock is held only
//! to read or change the state: the surface's methods, a call's answer and the drop of either's
//! values run with it free. It holds no text.
//!
//! **A removal is owed before it is made.** An end marks its slot as owing one, and
//! [`Shared::settle_removals`] makes what is owed. A removal that fails, or panics, is owed again,
//! and the pace thread makes it after a wait that grows, until it succeeds or the half closes; no
//! further call is needed. A slot that owes one is given to no live update. Every slot owes one when
//! the engine is made, which is the sweep of what an earlier run left.

use std::mem;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use framebind_core::plugin::{HALF_FAILED_CODE, HalfCall, PluginError};

use super::pace::{Held, Pace};
use super::{LatePost, LiveSurface, Outcome, PostedContent, Removal, ShowReply};
use crate::limits::{FIRST_END_RETRY_MS, MAX_END_RETRY_MS};
use crate::{MAX_LIVE_UPDATES, Promotion};

/// The longest a half's `close` waits for the removal of what it posted, in ms. The control
/// thread runs the close, and every half of the app shares it. Past the bound the removal goes on
/// on `framebind-live-pace`, for as long as the process lives. It is the last try: one that fails
/// is left to the first call of the app's next run, whose sweep removes it. The Kotlin half has no
/// twin: its `onDetach` removes on the main thread.
pub const MAX_CLOSE_REMOVAL_MS: u32 = 250;

/// How long after a removal that was only asked for ([`Removal::Asked`]) the second one is made, in
/// ms: the time a post that it overtook has to arrive. The Kotlin half has no twin.
const SECOND_REMOVAL_MS: u32 = 1_000;

pub(super) struct Shared<S> {
    pub(super) surface: S,
    state: Mutex<State>,
    /// Told of every change of `state` that a wait looks for.
    pub(super) changed: Condvar,
    /// Told of what only a test waits for.
    #[cfg(test)]
    pub(super) seen: Condvar,
}

pub(super) struct State {
    slots: [Slot; MAX_LIVE_UPDATES],
    /// The number of the newest post's live update; see [`Live::number`].
    last_number: u64,
    /// A call reached the surface's side, so the surface may hold something.
    was_called: bool,
    pub(super) is_closed: bool,
    /// A call uses the surface's slots.
    pub(super) is_in_call: bool,
    pub(super) pace: Pace,
    pub(super) clock: Clock,
    #[cfg(test)]
    pub(super) seams: super::fake_clock::Seams,
}

/// The time since the engine was made.
pub(super) struct Clock {
    started: Instant,
    #[cfg(test)]
    pub(super) fake: Option<super::fake_clock::FakeTime>,
}

impl Clock {
    fn new() -> Clock {
        Clock {
            started: Instant::now(),
            #[cfg(test)]
            fake: None,
        }
    }

    pub(super) fn now(&self) -> Duration {
        #[cfg(test)]
        if let Some(fake) = &self.fake {
            return fake.now;
        }
        self.started.elapsed()
    }
}

struct Slot {
    live: Option<Live>,
    /// The platform may show something here that no live update has.
    owes_removal: bool,
    /// When the second removal is due, after one that was only asked for.
    second_at: Option<Duration>,
    /// The removal that is owed is that second one, which no third follows.
    is_second: bool,
    /// The number of the live update that had the slot last; 0 for none.
    last_used: u64,
}

impl Slot {
    /// Has the slot owe a removal of its own, not the second of an earlier one.
    fn owe(&mut self) {
        self.owes_removal = true;
        self.is_second = false;
        self.second_at = None;
    }

    /// Whether no live update shows anything here.
    fn is_over(&self) -> bool {
        self.live.as_ref().is_none_or(|live| live.is_stale)
    }
}

/// A live update that has a slot.
struct Live {
    id: u32,
    /// Its own number: an id can come again, since the app's half counts up and wraps.
    number: u64,
    /// A show of it was answered as shown.
    was_shown: bool,
    /// What the last such answer said.
    promotion: Promotion,
    /// When the engine removes it if no show follows; `None` where the system does.
    stale_at: Option<Duration>,
    /// Its time passed, and the engine removed it. Its next show is answered as removed.
    is_stale: bool,
}

/// A show the surface answered.
pub(super) struct Posted {
    pub(super) slot: usize,
    pub(super) number: u64,
    pub(super) reply: ShowReply,
}

/// Where a show goes.
enum Place {
    Slot {
        slot: usize,
        number: u64,
        /// The live update has shown nothing yet.
        is_first: bool,
    },
    /// Its live update went stale, so nothing is posted, and this is the answer.
    Stale(Posted),
}

impl State {
    fn new() -> State {
        State {
            slots: std::array::from_fn(|_| Slot {
                live: None,
                owes_removal: true,
                second_at: None,
                is_second: false,
                last_used: 0,
            }),
            last_number: 0,
            was_called: false,
            is_closed: false,
            is_in_call: false,
            pace: Pace::default(),
            clock: Clock::new(),
            #[cfg(test)]
            seams: super::fake_clock::Seams::default(),
        }
    }

    fn is_current(&self, slot: usize, number: u64) -> bool {
        let live = self.slots[slot].live.as_ref();
        live.is_some_and(|live| live.number == number && !live.is_stale)
    }

    /// Ends the live update of every slot, and has every slot owe a removal.
    fn end_every_slot(&mut self) {
        for slot in &mut self.slots {
            slot.live = None;
            slot.owe();
        }
    }

    /// Gives live update `id` its slot, or the free one that was used longest ago: a late post of an
    /// ended live update then rarely finds a newer one in its slot. `None` when no slot is free.
    fn take_slot(&mut self, id: u32) -> Option<Place> {
        let is_its_own = |slot: &Slot| slot.live.as_ref().is_some_and(|live| live.id == id);
        if let Some(at) = self.slots.iter().position(is_its_own) {
            return self.known_place(at);
        }
        let is_free = |slot: &Slot| slot.live.is_none() && !slot.owes_removal;
        let free = self.slots.iter_mut().enumerate();
        let (at, slot) = free
            .filter(|(_, slot)| is_free(slot))
            .min_by_key(|(_, slot)| slot.last_used)?;
        self.last_number += 1;
        let number = self.last_number;
        slot.last_used = number;
        slot.live = Some(Live {
            id,
            number,
            was_shown: false,
            promotion: Promotion::Unsupported,
            stale_at: None,
            is_stale: false,
        });
        Some(Place::Slot {
            slot: at,
            number,
            is_first: true,
        })
    }

    /// The place of a show whose live update has slot `at`; a stale one gives it back.
    fn known_place(&mut self, at: usize) -> Option<Place> {
        let live = self.slots[at].live.take()?;
        let number = live.number;
        if live.is_stale {
            let reply = ShowReply {
                outcome: Outcome::Removed,
                promotion: live.promotion,
            };
            return Some(Place::Stale(Posted {
                slot: at,
                number,
                reply,
            }));
        }
        let is_first = !live.was_shown;
        self.slots[at].live = Some(live);
        Some(Place::Slot {
            slot: at,
            number,
            is_first,
        })
    }

    /// Files the surface's answer to a show, `None` when it failed or panicked. Whether the slot
    /// owes a removal for it: its live update ended while it was posted; or the surface says that
    /// it is gone, which it can be to the app and still on a lock screen; or the first show failed
    /// and could have posted all the same.
    fn file_answer(
        &mut self,
        slot: usize,
        number: u64,
        reply: Option<ShowReply>,
        stale_at: Option<Duration>,
    ) -> bool {
        let is_current = self.is_current(slot, number);
        let slot = &mut self.slots[slot];
        let Some(live) = slot.live.as_mut().filter(|_| is_current) else {
            slot.owe();
            return true;
        };
        let was_shown = live.was_shown;
        match reply.map(|reply| (reply.outcome, reply.promotion)) {
            Some((Outcome::Shown, promotion)) => {
                // It replaced what a second removal would be for. One that was refused did not.
                slot.second_at = None;
                live.was_shown = true;
                live.promotion = promotion;
                live.stale_at = stale_at;
                false
            }
            Some((Outcome::NotificationsOff | Outcome::ChannelOff, _)) => {
                // The app's half sends no end for one that was refused before it was shown.
                if !was_shown {
                    slot.live = None;
                }
                false
            }
            None if was_shown => false,
            Some((Outcome::Removed, _)) | None => {
                slot.live = None;
                slot.owe();
                true
            }
        }
    }

    /// Whether a removal is for the pace thread to make at `now`. Marks the slots of the ones whose
    /// time has come.
    pub(super) fn take_due_removals(&mut self, now: Duration) -> bool {
        let is_due = |at: Option<Duration>| at.is_some_and(|at| at <= now);
        let mut has_due = mem::take(&mut self.pace.is_removal_due) || is_due(self.pace.retry_at);
        for slot in &mut self.slots {
            if is_due(slot.second_at) {
                slot.owe();
                slot.is_second = true;
                has_due = true;
            }
            if let Some(live) = slot.live.as_mut().filter(|live| is_due(live.stale_at)) {
                live.stale_at = None;
                live.is_stale = true;
                slot.owe();
                has_due = true;
            }
        }
        has_due
    }

    /// When the pace thread has its next removal to make: `ZERO` for now, `None` for never.
    pub(super) fn next_removal_at(&self) -> Option<Duration> {
        if self.pace.is_removal_due {
            return Some(Duration::ZERO);
        }
        let of_slot = |slot: &Slot| {
            let stale_at = slot.live.as_ref().and_then(|live| live.stale_at);
            [slot.second_at, stale_at]
        };
        let of_slots = self.slots.iter().flat_map(of_slot);
        of_slots.chain([self.pace.retry_at]).flatten().min()
    }

    /// Takes what is owed: for each slot, whether a removal is, and whether it is a second one.
    fn take_owed(&mut self) -> [Option<IsSecond>; MAX_LIVE_UPDATES] {
        self.pace.retry_at = None;
        std::array::from_fn(|at| {
            let slot = &mut self.slots[at];
            let is_second = mem::take(&mut slot.is_second);
            mem::take(&mut slot.owes_removal).then_some(IsSecond(is_second))
        })
    }
}

/// Whether a removal is the second of one that was only asked for.
#[derive(Clone, Copy)]
struct IsSecond(bool);

impl<S: LiveSurface> Shared<S> {
    pub(super) fn new(surface: S) -> Shared<S> {
        Shared {
            surface,
            state: Mutex::new(State::new()),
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

    /// The live updates in play, and the answers that wait for their interval.
    pub(super) fn counts(&self) -> (usize, usize) {
        let state = self.lock();
        let live = state.slots.iter().filter(|slot| slot.live.is_some());
        (live.count(), state.pace.held.len())
    }

    /// Makes the removals that are owed, the first call's sweep among them, for a call that uses
    /// no slot.
    ///
    /// # Errors
    ///
    /// `PluginError::HostGone` once closed. A removal that fails stays owed and is no error of
    /// this call.
    pub(super) fn settle_before_call(self: &Arc<Self>) -> Result<(), PluginError> {
        let _turn = self.take_turn()?;
        let _still_owed = self.settle_removals();
        Ok(())
    }

    /// Posts a show, in the slot of its live update.
    ///
    /// # Errors
    ///
    /// The call's answer: `BadMessage` for one live update too many, or what the surface gave.
    pub(super) fn post(
        self: &Arc<Self>,
        id: u32,
        content: PostedContent<'_>,
        call: &HalfCall,
    ) -> Result<Posted, PluginError> {
        let _turn = self.take_turn()?;
        let settled = self.settle_removals();
        if call.is_cancelled() {
            return Err(PluginError::Cancelled);
        }
        let (slot, number, is_first) = match self.admit(id, settled)? {
            Place::Slot {
                slot,
                number,
                is_first,
            } => (slot, number, is_first),
            Place::Stale(posted) => return Ok(posted),
        };
        let unfiled = UnfiledShow {
            shared: self,
            slot,
            number,
        };
        let content = content.for_surface(self.surface.keeps_off_lock_screen());
        let time_limit = Duration::from_millis(content.stale_after_ms.into());
        let shared = Arc::clone(self);
        let late = LatePost::new(move || shared.post_landed(slot, number));
        let answer = self.surface.show(slot, is_first, &content, late);
        let times_it = !self.surface.removes_stale_posts();
        mem::forget(unfiled);
        let mut state = self.lock();
        let stale_at = times_it.then(|| state.clock.now() + time_limit);
        let reply = answer.as_ref().ok().copied();
        let owes_removal = state.file_answer(slot, number, reply, stale_at);
        drop(state);
        if owes_removal {
            // A failure leaves it owed; the show's own answer says what the app needs.
            let _still_owed = self.settle_removals();
        }
        answer.map(|reply| Posted {
            slot,
            number,
            reply,
        })
    }

    /// A place for a show of `id`. When there is none, the answer is `settled`'s error if a removal
    /// that failed keeps a slot back.
    fn admit(&self, id: u32, settled: Result<(), PluginError>) -> Result<Place, PluginError> {
        let mut state = self.lock();
        if state.is_closed {
            return Err(PluginError::HostGone);
        }
        let place = state.take_slot(id);
        drop(state);
        match place {
            Some(place) => Ok(place),
            None => Err(settled.err().unwrap_or(PluginError::BadMessage)),
        }
    }

    /// The platform took a post after its show had given up on it.
    fn post_landed(self: &Arc<Self>, slot: usize, number: u64) {
        let mut state = self.lock();
        if state.is_current(slot, number) {
            // Its live update's end removes it.
            return;
        }
        state.slots[slot].owe();
        state.pace.is_removal_due = true;
        drop(state);
        self.wake_pace_thread();
    }

    /// Ends live update `id` and answers its held show. One the engine does not know succeeds,
    /// unless a removal is owed that still fails.
    pub(super) fn end(self: &Arc<Self>, id: u32) -> Result<(), PluginError> {
        self.end_slots(|state| {
            let slot = state
                .slots
                .iter()
                .position(|slot| slot.live.as_ref().is_some_and(|live| live.id == id));
            let Some(slot) = slot else {
                return Vec::new();
            };
            state.slots[slot].owe();
            let number = state.slots[slot].live.take().map(|live| live.number);
            let held = &mut state.pace.held;
            let at = held.iter().position(|held| Some(held.number) == number);
            at.map(|at| held.swap_remove(at)).into_iter().collect()
        })
    }

    /// Ends every live update, and has the surface remove what every slot holds, known or not.
    pub(super) fn end_all(self: &Arc<Self>) -> Result<(), PluginError> {
        self.end_slots(|state| {
            state.end_every_slot();
            mem::take(&mut state.pace.held)
        })
    }

    /// Notes an end that came in a call that never runs, since the host closed. Each live update ends
    /// with the close anyway; what an earlier run left goes with it now, as at any first call.
    pub(super) fn note_unrun_end(&self) {
        self.lock().was_called = true;
    }

    /// Runs `end`, which marks slots and takes the answers held for them, makes the removals and
    /// then sends those answers.
    ///
    /// # Errors
    ///
    /// The first failure of a removal, which the engine makes again by itself; so a surface's
    /// `Busy`, which would have the app's half send its end again, is a failure of the plugin.
    fn end_slots(
        self: &Arc<Self>,
        end: impl FnOnce(&mut State) -> Vec<Held>,
    ) -> Result<(), PluginError> {
        // Noted before the turn, which a close can take away: what an earlier run left goes then too.
        let was_called = mem::replace(&mut self.lock().was_called, true);
        let turn = self.take_turn();
        if turn.is_err() && !was_called {
            // The close came first and knew of no call. After any other call it removed everything.
            self.lock().pace.is_removal_due = true;
            self.wake_pace_thread();
        }
        let turn = turn?;
        let ended = end(&mut self.lock());
        let settled = self.settle_removals();
        drop(turn);
        for held in ended {
            held.answer();
        }
        settled.map_err(|error| match error {
            PluginError::Busy => PluginError::Plugin {
                code: HALF_FAILED_CODE,
                message: "a removal failed".to_owned(),
            },
            error => error,
        })
    }

    /// Makes the removals that are owed. The first error, after each was tried; what failed is
    /// owed again, and has a time for the next try.
    pub(super) fn settle_removals(self: &Arc<Self>) -> Result<(), PluginError> {
        let owed = self.lock().take_owed();
        if owed.iter().all(Option::is_none) {
            return Ok(());
        }
        let mut unsettled = Unsettled { shared: self, owed };
        let mut settled = Ok(());
        if owed.iter().all(Option::is_some) {
            let removal = self.surface.end_all()?;
            for slot in 0..MAX_LIVE_UPDATES {
                unsettled.removed(slot, removal);
            }
        } else {
            for (slot, _) in owed.iter().enumerate().filter(|(_, owed)| owed.is_some()) {
                match self.surface.end(slot) {
                    Ok(removal) => unsettled.removed(slot, removal),
                    Err(error) => settled = settled.and(Err(error)),
                }
            }
        }
        settled
    }

    /// Waits until the surface is free, and takes it for a call.
    fn take_turn(&self) -> Result<Turn<'_, S>, PluginError> {
        let is_taken =
            |state: &mut State| !state.is_closed && (state.is_in_call || state.pace.is_removing);
        let mut state = self
            .changed
            .wait_while(self.lock(), is_taken)
            .unwrap_or_else(PoisonError::into_inner);
        if state.is_closed {
            return Err(PluginError::HostGone);
        }
        state.was_called = true;
        // The call tries at once what is owed, and what fails then is tried again soon.
        state.pace.retry_wait_ms = FIRST_END_RETRY_MS;
        state.is_in_call = true;
        Ok(Turn(self))
    }

    /// Ends every live update for good, drops the held answers, and has the pace thread remove
    /// what may be on screen, once. Waits for nothing. A call that runs now undoes its own post.
    pub(super) fn begin_close(self: &Arc<Self>) {
        let mut state = self.lock();
        if state.is_closed {
            return;
        }
        state.is_closed = true;
        #[cfg(test)]
        self.seen.notify_all();
        let held = mem::take(&mut state.pace.held);
        let may_show =
            |slot: &Slot| slot.live.is_some() || slot.owes_removal || slot.second_at.is_some();
        // A removal under way took its marks, and may fail; a show under way may post.
        let is_in_use = state.is_in_call || state.pace.is_removing;
        let has_removal = state.was_called && (is_in_use || state.slots.iter().any(may_show));
        state.pace.retry_at = None;
        state.end_every_slot();
        state.pace.is_removal_due |= has_removal;
        // The pace thread may never come back from the removal that it makes.
        let needs_another = has_removal && state.pace.is_removing;
        state.pace.is_close_removing = needs_another;
        drop(state);
        for held in held {
            held.reply.send(Err(PluginError::HostGone));
        }
        self.changed.notify_all();
        if needs_another {
            self.start_close_thread();
        }
        if has_removal {
            self.wake_pace_thread();
        }
    }

    /// Waits until nothing uses the surface, at most `MAX_CLOSE_REMOVAL_MS`.
    pub(super) fn wait_for_removal(&self) {
        let mut state = self.lock();
        let end = state.clock.now() + Duration::from_millis(MAX_CLOSE_REMOVAL_MS.into());
        while (state.is_in_call || state.pace.is_busy()) && state.clock.now() < end {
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
        let (state, end) = self.note_wait(state, end);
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

/// A call's use of the surface, given back when it drops, by a panic of the surface's too.
struct Turn<'a, S: LiveSurface>(&'a Shared<S>);

impl<S: LiveSurface> Drop for Turn<'_, S> {
    fn drop(&mut self) {
        self.0.lock().is_in_call = false;
        self.0.changed.notify_all();
    }
}

/// A show that the surface has not answered. When it drops, by a panic of the surface's, the show
/// counts as failed, and the pace thread removes what it may have posted.
struct UnfiledShow<'a, S: LiveSurface> {
    shared: &'a Arc<Shared<S>>,
    slot: usize,
    number: u64,
}

impl<S: LiveSurface> Drop for UnfiledShow<'_, S> {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        let owes_removal = state.file_answer(self.slot, self.number, None, None);
        state.pace.is_removal_due |= owes_removal;
        drop(state);
        if owes_removal {
            self.shared.wake_pace_thread();
        }
    }
}

/// Removals being made. Those left when it drops, by an error or a panic of the surface's, are owed
/// again, and the pace thread makes them after a wait that doubles from `FIRST_END_RETRY_MS` to
/// `MAX_END_RETRY_MS`; after the close it makes none.
struct Unsettled<'a, S: LiveSurface> {
    shared: &'a Arc<Shared<S>>,
    owed: [Option<IsSecond>; MAX_LIVE_UPDATES],
}

impl<S: LiveSurface> Unsettled<'_, S> {
    /// The surface removed what `slot` holds, or asked for it; then a second removal is due, unless
    /// this is one or a live update shows something there.
    fn removed(&mut self, slot: usize, removal: Removal) {
        let is_second = self.owed[slot].take().is_some_and(|IsSecond(is)| is);
        if removal == Removal::Done || is_second {
            return;
        }
        let mut state = self.shared.lock();
        let second_at = state.clock.now() + Duration::from_millis(SECOND_REMOVAL_MS.into());
        let slot = &mut state.slots[slot];
        if !slot.is_over() {
            return;
        }
        slot.second_at = Some(second_at);
        drop(state);
        self.shared.wake_pace_thread();
    }
}

impl<S: LiveSurface> Drop for Unsettled<'_, S> {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        if self.owed.iter().all(Option::is_none) {
            state.pace.retry_wait_ms = FIRST_END_RETRY_MS;
            return;
        }
        let is_closed = state.is_closed;
        for (slot, owed) in state.slots.iter_mut().zip(self.owed) {
            match owed {
                None => {}
                // The close can have made its own removal beside this one, with a second to come.
                Some(_) if is_closed => slot.owes_removal = true,
                Some(_) => slot.owe(),
            }
        }
        if is_closed {
            return;
        }
        let wait_ms = state.pace.retry_wait_ms;
        state.pace.retry_wait_ms = wait_ms.saturating_mul(2).min(MAX_END_RETRY_MS);
        state.pace.retry_at = Some(state.clock.now() + Duration::from_millis(wait_ms.into()));
        drop(state);
        self.shared.wake_pace_thread();
    }
}
