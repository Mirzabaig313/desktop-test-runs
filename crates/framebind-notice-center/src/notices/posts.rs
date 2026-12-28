//! Which posts are over, and which may still arrive.
//!
//! A slot has a shown and a scheduled notification under one name. The system replaces and removes
//! them separately, so each has its own [`Account`].
//!
//! A scheduled notification that has come due can still be on its way after its removal, and would
//! replace a show made then. [`Posts::settle`] notes it as [`Coming`], and the show waits for it.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use super::{Kind, NoticeId, Removal, SECOND_REMOVAL_MS, Scope};

/// One plugin's posts in this process, shared by all its halves. It holds numbers only.
pub(crate) struct Posts {
    /// The run of the app, not 0.
    run: u64,
    state: Mutex<State>,
}

struct State {
    last: u64,
    slots: Vec<Slot>,
}

#[derive(Clone, Copy)]
struct Slot {
    shown: Account,
    /// Starts as [`Arrival::Expected`], since an earlier run may have scheduled one.
    scheduled: Account,
    /// A scheduled one that was removed as it came due and may still arrive.
    coming: Option<Coming>,
    /// The run and number of the last scheduled one that the delegate refused. It never arrives.
    refused: (u64, u64),
    is_posting: bool,
}

/// A scheduled one that was in neither of the system's lists when it was removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Coming {
    pub(super) run: u64,
    pub(super) number: u64,
    /// It has arrived by then, if it arrives at all.
    pub(super) until: Instant,
}

impl Coming {
    pub(super) fn is(&self, id: &NoticeId) -> bool {
        (id.run, id.number) == (self.run, self.number)
    }
}

/// How long the system may take to bring a due notification on screen, in milliseconds.
const ARRIVAL_MS: u32 = 1_000;

/// How much too early one may come, in milliseconds.
const EARLY_MS: u32 = 100;

#[derive(Clone, Copy)]
struct Account {
    /// 0 for none.
    newest: u64,
    /// Posts up to this number are over.
    ended: u64,
    ends: u64,
    arrival: Arrival,
    landings: u64,
    /// When the newest one is due. `None` if it is not scheduled.
    due: Option<Due>,
}

/// A time by two clocks. `awake` stands still while the device sleeps, and the user can change
/// `wall`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Due {
    pub(super) awake: Instant,
    pub(super) wall: SystemTime,
}

impl Due {
    pub(super) fn after(self, after: Duration) -> Due {
        Due {
            awake: self.awake + after,
            wall: self.wall + after,
        }
    }

    /// The earlier of the two, on the `awake` clock. `now` is the present by both.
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
    /// A removal found none at this time. Whatever was on its way then has arrived a second later.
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

    /// Whether a removal begun at `began`, after which the system lists nothing, is the last one
    /// needed. A second one that comes too soon proves no more than the first.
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

    /// Called after a removal of what is scheduled. Notes one of this slot, `at`, that came due
    /// before the removal was carried out. The system lists a notification until its time, so one
    /// that was listed before the removal and is due after its end was removed in time.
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
            // Both clocks are known for this run's newest post. Another only says its own time. It
            // was waiting when the removal began, whatever the clock says now.
            let is_own = (id.run, id.number) == (run, self.scheduled.newest);
            let due = own_due.filter(|_| is_own).or(id.due);
            let due = due.map(|due| due.max(looked.began));
            is_late(due).then(|| (id.run, id.number, there_by(due)))
        } else {
            // One of this run's that was no longer listed: its time had come.
            let own = &self.scheduled;
            let is_open = own.newest > 0 && own.arrival == Arrival::Expected;
            is_open.then(|| (run, own.newest, there_by(own_due)))
        };
        if let Some((run, number, until)) = coming.filter(|(.., until)| *until > looked.ended) {
            self.coming = Some(Coming { run, number, until });
        }
    }
}

pub(super) struct Looked<'a> {
    /// The notifications listed before the last look, which found none.
    pub(super) seen: &'a [NoticeId],
    /// When the removal began, before its first look.
    pub(super) began: Instant,
    pub(super) ended: Instant,
    /// `ended` by the user's clock.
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

    /// A poisoned lock is safe to use: no foreign code runs under it.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Begins a post of `slot`. `None` while another one is under way: two posts under one name
    /// could land in either order.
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

    #[cfg(test)]
    pub(crate) fn ends(&self, slot: usize) -> u64 {
        self.lock().slots[slot].shown.ends
    }

    #[cfg(test)]
    pub(crate) fn begin(&self, slot: usize, ends: u64) -> Option<NoticeId> {
        self.begin_post(slot, Kind::Shown, ends)
    }

    /// A new post of `kind` in `slot`. `None` if the slot was ended more than `ends` times.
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

    /// Called before a schedule replaces what waits in `slot`. If that is due about `now`, it may
    /// have left the system's list already and will still arrive.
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

    pub(super) fn is_due_at(&self, slot: usize, due: Due) {
        self.lock().slots[slot].scheduled.due = Some(due);
    }

    /// A scheduled notification that could still arrive on top of a show of `slot`.
    pub(super) fn coming(&self, slot: usize) -> Option<Coming> {
        let state = self.lock();
        let slot = &state.slots[slot];
        slot.coming
            .filter(|coming| slot.refused != (coming.run, coming.number))
    }

    pub(super) fn has_come(&self, slot: usize) {
        self.lock().slots[slot].coming = None;
    }

    pub(crate) fn refused(&self, id: NoticeId) {
        if let (Kind::Scheduled, Some(slot)) = (id.kind, self.lock().slots.get_mut(id.slot)) {
            slot.refused = (id.run, id.number);
        }
    }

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

    /// Makes every removal so far old enough for the second one.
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

    #[cfg(test)]
    pub(crate) fn end(&self, slots: &[usize]) {
        self.end_in(slots, Scope::Both);
    }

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

    /// Whether the post `id` is over. Posts of other runs are, and so is number 0, which no post
    /// has.
    pub(crate) fn is_over(&self, id: NoticeId) -> bool {
        let mut state = self.lock();
        let slot = state.slots.get_mut(id.slot);
        id.run != self.run || slot.is_none_or(|slot| id.number <= slot.account(id.kind).ended)
    }

    /// Whether `id` is over and has no newer post in its place, so that what the system has under
    /// its name must go.
    pub(super) fn is_newest_over(&self, id: NoticeId) -> bool {
        let mut state = self.lock();
        let account = state.slots[id.slot].account(id.kind);
        account.newest == id.number && id.number <= account.ended
    }

    /// Whether `id` is a post of an earlier run that this run has not removed.
    pub(crate) fn is_left(&self, id: NoticeId) -> bool {
        let mut state = self.lock();
        let slot = state.slots.get_mut(id.slot);
        let is_of_another_run = id.run != self.run && id.run != 0 && id.number != 0;
        is_of_another_run && slot.is_some_and(|slot| slot.account(id.kind).ends == 0)
    }

    /// The result of a removal of `slots`, once the system lists nothing in `scope`.
    pub(super) fn settle(&self, slots: &[usize], scope: Scope, looked: &Looked<'_>) -> Removal {
        let mut state = self.lock();
        let mut removal = Removal::Done;
        for at in slots {
            let slot = &mut state.slots[*at];
            if scope == Scope::Scheduled {
                slot.note_coming(*at, self.run, looked);
                if slot.scheduled.arrival == Arrival::Expected {
                    // It may have come due just before, and is then in neither list until it is on
                    // screen.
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

pub(super) struct Turn<'a> {
    posts: &'a Posts,
    slot: usize,
    kind: Kind,
    /// How often the slot's posts of this kind had been ended.
    ends: u64,
    landings: u64,
    /// The newest one before, and whether it may still arrive.
    before: (u64, Arrival),
}

impl Turn<'_> {
    /// Makes the post. `None` if the slot was ended since the turn began.
    pub(super) fn begin(&self) -> Option<NoticeId> {
        self.posts.begin_post(self.slot, self.kind, self.ends)
    }

    /// Whether an ended notification can still arrive and needs a second removal. A scheduled one
    /// is gone once nothing waits, so it never does.
    pub(super) fn owes_second(&self) -> bool {
        self.kind == Kind::Shown && matches!(self.before.1, Arrival::AskedOnce(_))
    }

    /// Restores the slot after the system refused the post `id`. A removal or a late landing since
    /// then takes precedence.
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
