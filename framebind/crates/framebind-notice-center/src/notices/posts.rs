//! Which posts of notifications are over, and which may still arrive.
//!
//! A slot has two notifications under its one name: the one that is shown, and the one that is
//! scheduled. Each has an [`Account`] of its own, since the system replaces and removes them apart.
//!
//! **One that has come due** can still be on its way when its removal is over, and would come on
//! top of a show that is made then. [`Posts::settle`] notes it as [`Coming`], and that show waits
//! for it.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use super::{Kind, NoticeId, Removal, SECOND_REMOVAL_MS, Scope};

/// One plugin's posts in this process: every half of it posts under the same names. It holds
/// numbers only.
pub(crate) struct Posts {
    /// The run of the app, not 0.
    run: u64,
    state: Mutex<State>,
}

struct State {
    /// The number of the newest post of either kind; the first is 1.
    last: u64,
    slots: Vec<Slot>,
}

#[derive(Clone, Copy)]
struct Slot {
    shown: Account,
    /// Its `arrival` says whether one that was scheduled may still come on screen. An earlier run
    /// can have scheduled one, so it starts as [`Arrival::Expected`].
    scheduled: Account,
    /// A scheduled one that was removed as it came due, and may still come on screen.
    coming: Option<Coming>,
    /// The run and the number of the last scheduled one that the delegate refused to show: it
    /// never comes.
    refused: (u64, u64),
    /// A post of the slot is under way.
    is_posting: bool,
}

/// A scheduled one that is in neither of the system's lists, unless its removal took it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Coming {
    pub(super) run: u64,
    pub(super) number: u64,
    /// It is there by then.
    pub(super) until: Instant,
}

impl Coming {
    /// Whether `id` is this one.
    pub(super) fn is(&self, id: &NoticeId) -> bool {
        (id.run, id.number) == (self.run, self.number)
    }
}

/// How long the system may take to bring one on screen that is due, in milliseconds.
const ARRIVAL_MS: u32 = 1_000;

/// How much sooner than its time one may come, in milliseconds.
const EARLY_MS: u32 = 100;

/// The posts of one kind in a slot.
#[derive(Clone, Copy)]
struct Account {
    /// The newest one; 0 for none.
    newest: u64,
    /// Those up to this number are over.
    ended: u64,
    /// How often they were ended.
    ends: u64,
    arrival: Arrival,
    /// How often the system took one.
    landings: u64,
    /// When the newest one is due; `None` for one that is not scheduled.
    due: Option<Due>,
}

/// A time by two clocks: the first stands still while the device sleeps, and the user can set the
/// second.
#[derive(Clone, Copy, Debug)]
pub(super) struct Due {
    pub(super) awake: Instant,
    pub(super) wall: SystemTime,
}

impl Due {
    /// `after` later.
    pub(super) fn after(self, after: Duration) -> Due {
        Due {
            awake: self.awake + after,
            wall: self.wall + after,
        }
    }

    /// The earlier of the two, as the first clock has it, when it is `now` by both.
    fn earliest(self, now: Due) -> Instant {
        let by_wall = match self.wall.duration_since(now.wall) {
            Ok(left) => now.awake + left,
            Err(past) => now.awake.checked_sub(past.duration()).unwrap_or(self.awake),
        };
        self.awake.min(by_wall)
    }
}

/// Whether the system may still bring the newest post on screen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arrival {
    /// None is on its way.
    Settled,
    Expected,
    /// At this time a removal found none on screen, or, for a scheduled one, none that waits for
    /// its time. What was on its way then is there a second later.
    AskedOnce(Instant),
}

impl Account {
    const fn new(arrival: Arrival) -> Account {
        Account {
            newest: 0,
            ended: 0,
            ends: 0,
            arrival,
            landings: 0,
            due: None,
        }
    }

    /// Whether a removal that was begun at `began`, and after which the system lists nothing, is
    /// the last one that is needed. One that comes too soon proves no more than the first one.
    fn is_settled(&self, has_arrived: bool, began: Instant) -> bool {
        let second = Duration::from_millis(SECOND_REMOVAL_MS.into());
        match self.arrival {
            Arrival::Settled => true,
            Arrival::Expected => has_arrived,
            Arrival::AskedOnce(at) => has_arrived || began.saturating_duration_since(at) >= second,
        }
    }
}

impl Slot {
    fn account(&mut self, kind: Kind) -> &mut Account {
        match kind {
            Kind::Shown => &mut self.shown,
            Kind::Scheduled => &mut self.scheduled,
        }
    }

    /// A removal of what is scheduled is over: whether one of this slot, `at`, came due before it
    /// was carried out. The system lists one that waits until its time, so one that was listed
    /// before the removal and is due later than its end was taken in time.
    fn note_coming(&mut self, at: usize, run: u64, looked: &Looked<'_>) {
        let early = Duration::from_millis(EARLY_MS.into());
        let arrival = Duration::from_millis(ARRIVAL_MS.into());
        let is_late = |due: Option<Instant>| due.is_none_or(|due| due <= looked.ended + early);
        let there_by =
            |due: Option<Instant>| due.map_or(looked.ended, |due| due.min(looked.ended)) + arrival;
        let own_due = self
            .scheduled
            .due
            .map(|due| due.earliest(looked.ended_by_both()));
        let waited = looked.seen.iter().rfind(|id| id.slot == at);
        let coming = if let Some(id) = waited {
            // Of this run's newest both clocks are known, of another what it says itself. It waited
            // as the removal began, whatever a clock that was set since makes of that.
            let is_own = (id.run, id.number) == (run, self.scheduled.newest);
            let due = own_due.filter(|_| is_own).or(id.due);
            let due = due.map(|due| due.max(looked.began));
            is_late(due).then(|| (id.run, id.number, there_by(due)))
        } else {
            // One of this run's that the system did not list any more: its time had come.
            let own = &self.scheduled;
            let is_open = own.newest > 0 && own.arrival == Arrival::Expected;
            is_open.then(|| (run, own.newest, there_by(own_due)))
        };
        if let Some((run, number, until)) = coming.filter(|(.., until)| *until > looked.ended) {
            self.coming = Some(Coming { run, number, until });
        }
    }
}

/// What a removal saw.
pub(super) struct Looked<'a> {
    /// The notifications that the system listed, before the last look, which found none.
    pub(super) seen: &'a [NoticeId],
    /// When the removal was begun, and so before its first look.
    pub(super) began: Instant,
    /// The time after its last look.
    pub(super) ended: Instant,
    /// The same by the clock that the user sets.
    pub(super) ended_wall: SystemTime,
}

impl Looked<'_> {
    fn ended_by_both(&self) -> Due {
        Due {
            awake: self.ended,
            wall: self.ended_wall,
        }
    }
}

impl Posts {
    /// The posts of a plugin with `count` slots, in this run of the app.
    pub(crate) fn new(run: u64, count: usize) -> Posts {
        let slot = Slot {
            shown: Account::new(Arrival::Settled),
            scheduled: Account::new(Arrival::Expected),
            coming: None,
            refused: (0, 0),
            is_posting: false,
        };
        Posts {
            run,
            state: Mutex::new(State {
                last: 0,
                slots: vec![slot; count],
            }),
        }
    }

    pub(crate) fn run(&self) -> u64 {
        self.run
    }

    /// No code of anyone else's runs under the lock, so a poisoned one is whole.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A post of `slot` begins; `None` while another one is under way. Two posts under one name at
    /// once could land in either order, and an end then looks for the wrong one.
    pub(super) fn begin_turn(&self, slot: usize, kind: Kind) -> Option<Turn<'_>> {
        let mut state = self.lock();
        let of = &mut state.slots[slot];
        if of.is_posting {
            return None;
        }
        of.is_posting = true;
        let account = of.account(kind);
        Some(Turn {
            posts: self,
            slot,
            kind,
            ends: account.ends,
            landings: account.landings,
            before: (account.newest, account.arrival),
        })
    }

    /// How often what `slot` shows was ended.
    #[cfg(test)]
    pub(crate) fn ends(&self, slot: usize) -> u64 {
        self.lock().slots[slot].shown.ends
    }

    /// A show that is posted now in `slot`; `None` when that was ended since it had `ends` ends.
    #[cfg(test)]
    pub(crate) fn begin(&self, slot: usize, ends: u64) -> Option<NoticeId> {
        self.begin_post(slot, Kind::Shown, ends)
    }

    /// A post of `kind` that is made now in `slot`; `None` when the slot's were ended since they
    /// had `ends` ends.
    pub(crate) fn begin_post(&self, slot: usize, kind: Kind, ends: u64) -> Option<NoticeId> {
        let mut state = self.lock();
        let number = state.last + 1;
        let account = state.slots[slot].account(kind);
        if account.ends != ends {
            return None;
        }
        account.newest = number;
        account.arrival = Arrival::Expected;
        state.last = number;
        Some(NoticeId {
            slot,
            run: self.run,
            number,
            kind,
            due: None,
        })
    }

    /// A schedule of `slot` is about to replace what waits there. When that is due about `now` it
    /// can have left the system's list already, and comes all the same.
    pub(super) fn note_replaced(&self, slot: usize, now: Due) {
        let early = Duration::from_millis(EARLY_MS.into());
        let arrival = Duration::from_millis(ARRIVAL_MS.into());
        let slot = &mut self.lock().slots[slot];
        let own = slot.scheduled;
        let is_open = own.newest > own.ended && own.arrival == Arrival::Expected;
        let due = own.due.map(|due| due.earliest(now));
        let now = now.awake;
        let due = due.filter(|due| is_open && *due <= now + early);
        if let Some(until) = due
            .map(|due| due.min(now) + arrival)
            .filter(|until| *until > now)
        {
            slot.coming = Some(Coming {
                run: self.run,
                number: own.newest,
                until,
            });
        }
    }

    /// The newest scheduled one of `slot` is due at this time.
    pub(super) fn is_due_at(&self, slot: usize, due: Due) {
        self.lock().slots[slot].scheduled.due = Some(due);
    }

    /// The scheduled one that would come on top of a show of `slot` that is made before its time.
    pub(super) fn coming(&self, slot: usize) -> Option<Coming> {
        let state = self.lock();
        let slot = &state.slots[slot];
        slot.coming
            .filter(|coming| slot.refused != (coming.run, coming.number))
    }

    /// Nothing scheduled of `slot` can come any more.
    pub(super) fn has_come(&self, slot: usize) {
        self.lock().slots[slot].coming = None;
    }

    /// The delegate did not show `id`, which the system asked it about.
    pub(crate) fn refused(&self, id: NoticeId) {
        if let (Kind::Scheduled, Some(slot)) = (id.kind, self.lock().slots.get_mut(id.slot)) {
            slot.refused = (id.run, id.number);
        }
    }

    /// The system took a show in `slot`, maybe after an end looked for it.
    #[cfg(test)]
    pub(crate) fn landed(&self, slot: usize) {
        self.post_landed(slot, Kind::Shown);
    }

    /// The system took a post of `kind` in `slot`, maybe after an end looked for it.
    pub(super) fn post_landed(&self, slot: usize, kind: Kind) {
        let mut state = self.lock();
        let account = state.slots[slot].account(kind);
        account.arrival = Arrival::Expected;
        account.landings += 1;
    }

    /// Has every removal that was asked for be old enough for the second one.
    #[cfg(test)]
    pub(crate) fn age_removals(&self) {
        let second = Duration::from_millis(SECOND_REMOVAL_MS.into());
        for slot in &mut self.lock().slots {
            for kind in [Kind::Shown, Kind::Scheduled] {
                if let Arrival::AskedOnce(at) = &mut slot.account(kind).arrival {
                    *at = at.checked_sub(second).expect("a clock older than a second");
                }
            }
        }
    }

    /// The posts made so far in `slots` are over.
    #[cfg(test)]
    pub(crate) fn end(&self, slots: &[usize]) {
        self.end_in(slots, Scope::Both);
    }

    /// The posts made so far in `slots`, of the kinds that `scope` has, are over.
    pub(crate) fn end_in(&self, slots: &[usize], scope: Scope) {
        let mut state = self.lock();
        let last = state.last;
        for slot in slots {
            for kind in scope.kinds() {
                let account = state.slots[*slot].account(*kind);
                account.ended = last;
                account.ends += 1;
            }
        }
    }

    /// Whether the post `id` is over. One of another run of the app is, and so is one with a number
    /// no post has, 0.
    pub(crate) fn is_over(&self, id: NoticeId) -> bool {
        let mut state = self.lock();
        let slot = state.slots.get_mut(id.slot);
        id.run != self.run || slot.is_none_or(|slot| id.number <= slot.account(id.kind).ended)
    }

    /// Whether `id` is over and nothing newer was posted in its place: what the system has under its
    /// name has to go.
    pub(super) fn is_newest_over(&self, id: NoticeId) -> bool {
        let mut state = self.lock();
        let account = state.slots[id.slot].account(id.kind);
        account.newest == id.number && id.number <= account.ended
    }

    /// Whether `id` is a post of an earlier run of the app that this run did not remove.
    pub(crate) fn is_left(&self, id: NoticeId) -> bool {
        let mut state = self.lock();
        let slot = state.slots.get_mut(id.slot);
        let is_of_another_run = id.run != self.run && id.run != 0 && id.number != 0;
        is_of_another_run && slot.is_some_and(|slot| slot.account(id.kind).ends == 0)
    }

    /// What an end of `slots` did, once the system lists nothing of what `scope` has.
    pub(super) fn settle(&self, slots: &[usize], scope: Scope, looked: &Looked<'_>) -> Removal {
        let mut state = self.lock();
        let mut removal = Removal::Done;
        for at in slots {
            let slot = &mut state.slots[*at];
            if scope == Scope::Scheduled {
                slot.note_coming(*at, self.run, looked);
                if slot.scheduled.arrival == Arrival::Expected {
                    // Its time can have come just before: it is in neither of the system's lists
                    // until it is on screen.
                    slot.scheduled.arrival = Arrival::AskedOnce(looked.ended);
                }
                continue;
            }
            let has_arrived = |kind, newest| {
                let mut seen = looked.seen.iter();
                seen.any(|id| {
                    (id.slot, id.run, id.kind) == (*at, self.run, kind) && id.number >= newest
                })
            };
            let shown = &mut slot.shown;
            let is_shown_gone =
                shown.is_settled(has_arrived(Kind::Shown, shown.newest), looked.began);
            shown.arrival = if is_shown_gone {
                Arrival::Settled
            } else {
                Arrival::AskedOnce(looked.ended)
            };
            if !is_shown_gone {
                removal = Removal::Asked;
            }
            if scope == Scope::Shown {
                let scheduled = &mut slot.scheduled;
                let has_come = has_arrived(Kind::Scheduled, scheduled.newest);
                if scheduled.is_settled(has_come, looked.began) {
                    scheduled.arrival = Arrival::Settled;
                    slot.coming = None;
                } else {
                    removal = Removal::Asked;
                }
            }
        }
        removal
    }
}

/// The one post of a slot that is under way, until it drops.
pub(super) struct Turn<'a> {
    posts: &'a Posts,
    slot: usize,
    kind: Kind,
    /// How often the slot's posts of this kind were ended before this one.
    ends: u64,
    /// How often one had landed by then.
    landings: u64,
    /// The newest of them before this one, and whether it may still arrive.
    before: (u64, Arrival),
}

impl Turn<'_> {
    /// The post, made now; `None` when the slot was ended since the turn began.
    pub(super) fn begin(&self) -> Option<NoticeId> {
        self.posts.begin_post(self.slot, self.kind, self.ends)
    }

    /// Whether the slot is owed a second removal of what it shows: an ended one can still arrive.
    /// The removal of a scheduled one is over once nothing waits, so none is owed for it.
    pub(super) fn owes_second(&self) -> bool {
        self.kind == Kind::Shown && matches!(self.before.1, Arrival::AskedOnce(_))
    }

    /// The system refused the post `id`, so the slot is as it was before. What a removal, or an
    /// older post that landed, has said of the slot since then stays.
    pub(super) fn take_back(&self, id: NoticeId) {
        let mut state = self.posts.lock();
        let account = state.slots[self.slot].account(self.kind);
        let is_as_left = account.ends == self.ends && account.landings == self.landings;
        if account.newest == id.number && is_as_left {
            (account.newest, account.arrival) = self.before;
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.posts.lock().slots[self.slot].is_posting = false;
    }
}
