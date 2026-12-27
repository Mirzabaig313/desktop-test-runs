//! What the engine still has to remove, id by id. Plain values: the lock around them, the threads
//! and the calls are `shared`'s.
//!
//! **A debt is there before its removal is made, and goes only with the proof that it held.** A
//! removal that fails, hangs or panics leaves it. A show that was taken pays the debt of its id for
//! what is on screen, since it stands in the place of what had to go; so no removal that is made
//! later reaches it.
//!
//! **A removal is made twice** where the first proves too little: the system was only asked, or the
//! id was posted in this run, and that post may still be on its way. What is on screen and what is
//! scheduled have an account each: a newer show ends the second removal of the first, and never
//! that of the second.

use std::time::Duration;

use super::Removal;
use crate::limits::{FIRST_CLEAR_RETRY_MS, MAX_CLEAR_RETRY_MS, SECOND_REMOVAL_MS};
use crate::{MAX_NOTIFICATIONS, NotificationId};

const IDS: usize = MAX_NOTIFICATIONS as usize;

/// Every id there is.
pub(super) fn every_id() -> Vec<NotificationId> {
    (0..MAX_NOTIFICATIONS)
        .filter_map(NotificationId::try_new)
        .collect()
}

pub(super) struct Debts {
    ids: [IdState; IDS],
    /// The number of the newest [`Debt`].
    last_number: u64,
    /// The pace thread makes what is owed now.
    is_due: bool,
    /// When it makes again what failed.
    retry_at: Option<Duration>,
    /// The wait after the next failure.
    retry_wait_ms: u32,
}

#[derive(Default)]
struct IdState {
    shown: Account,
    scheduled: Account,
    /// How many removes and clears came for the id. A post that was made before the newest one and
    /// lands after it has to go.
    removals: u64,
    /// A post of the id is not over, so no other one is made.
    is_held: bool,
}

/// What an id has on screen, or what it has scheduled.
#[derive(Default)]
struct Account {
    debt: Option<Debt>,
    /// When the second removal is made.
    second_at: Option<Duration>,
    /// This run posted, and no second removal was made since: a removal can have overtaken the
    /// post.
    was_posted: bool,
    /// The removal before the second one proved nothing.
    was_only_asked: bool,
}

/// Something has to be removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Debt {
    /// Its own, so that one which came during a removal outlives it.
    number: u64,
    /// The second removal, which no third follows.
    is_second: bool,
}

impl Account {
    /// The removal for `debt` was made. Another one follows a second later, when `is_unproved` or a
    /// post can still be on its way.
    fn pay(&mut self, debt: Debt, is_unproved: bool, second_at: Duration) {
        if self.debt != Some(debt) {
            return;
        }
        self.debt = None;
        if debt.is_second {
            self.was_posted = false;
        } else if is_unproved || self.was_posted {
            self.second_at = Some(second_at);
        }
    }
}

/// What a removal is made for.
pub(super) struct Owed {
    shown: Vec<(NotificationId, Debt)>,
    scheduled: Vec<(NotificationId, Debt)>,
}

fn ids_of(debts: &[(NotificationId, Debt)]) -> Vec<NotificationId> {
    debts.iter().map(|(id, _)| *id).collect()
}

impl Owed {
    /// The ids whose notifications on screen go.
    pub(super) fn shown(&self) -> Vec<NotificationId> {
        ids_of(&self.shown)
    }

    /// The ids whose scheduled ones go.
    pub(super) fn scheduled(&self) -> Vec<NotificationId> {
        ids_of(&self.scheduled)
    }
}

impl Default for Debts {
    fn default() -> Debts {
        Debts {
            ids: std::array::from_fn(|_| IdState::default()),
            last_number: 0,
            is_due: false,
            retry_at: None,
            retry_wait_ms: FIRST_CLEAR_RETRY_MS,
        }
    }
}

fn second_after(now: Duration) -> Duration {
    now + Duration::from_millis(SECOND_REMOVAL_MS.into())
}

impl Debts {
    fn id(&mut self, id: NotificationId) -> &mut IdState {
        // A `NotificationId` is under `MAX_NOTIFICATIONS`.
        &mut self.ids[id.number() as usize]
    }

    fn next_debt(&mut self, is_second: bool) -> Option<Debt> {
        self.last_number += 1;
        Some(Debt {
            number: self.last_number,
            is_second,
        })
    }

    /// Everything of `id` has to go.
    fn owe(&mut self, id: NotificationId) {
        let debt = self.next_debt(false);
        let state = self.id(id);
        for account in [&mut state.shown, &mut state.scheduled] {
            account.debt = debt;
            account.second_at = None;
        }
    }

    /// The app removes `ids`. Its first failure is tried again soon. A try that is planned already
    /// stays, so that an app that removes often puts off no clear.
    pub(super) fn begin_removal(&mut self, ids: &[NotificationId]) {
        for id in ids {
            self.id(*id).removals += 1;
            self.owe(*id);
        }
        self.retry_wait_ms = FIRST_CLEAR_RETRY_MS;
    }

    /// A post of `id` starts, unless an earlier one is not over: the number of removals before it.
    pub(super) fn begin_post(&mut self, id: NotificationId, is_show: bool) -> Option<u64> {
        let state = self.id(id);
        if std::mem::replace(&mut state.is_held, true) {
            return None;
        }
        let account = if is_show {
            &mut state.shown
        } else {
            &mut state.scheduled
        };
        account.was_posted = true;
        Some(state.removals)
    }

    /// The post of `id` is over: the surface's call returned, and nothing comes behind it.
    pub(super) fn end_post(&mut self, id: NotificationId) {
        self.id(id).is_held = false;
    }

    /// The system took a post of `id` that was made after `removals` of them. Whether it has to go,
    /// since another came meanwhile.
    pub(super) fn post_landed(&mut self, id: NotificationId, removals: u64) -> bool {
        if self.id(id).removals == removals {
            return false;
        }
        self.owe(id);
        self.is_due = true;
        true
    }

    /// A show of `id`, made after `removals` of them, was taken at `now`, behind a removal of what
    /// the id had scheduled. The system works, so what else is owed is tried at once.
    pub(super) fn show_taken(&mut self, id: NotificationId, removals: u64, now: Duration) {
        let state = self.id(id);
        if state.removals == removals {
            state.shown.debt = None;
            state.shown.second_at = None;
            let scheduled = &mut state.scheduled;
            let was_second = scheduled.debt.take().is_some_and(|debt| debt.is_second);
            if scheduled.was_posted && !was_second {
                scheduled.second_at.get_or_insert(second_after(now));
            }
        }
        self.is_due |= self.is_owed();
    }

    /// Whether something of `id` that was removed less than a second ago can still come on screen,
    /// on top of a show made now: the system was only asked. Never for an id that was not removed.
    pub(super) fn can_be_overtaken(&self, id: NotificationId) -> bool {
        let shown = &self.ids[id.number() as usize].shown;
        shown.second_at.is_some() && shown.was_only_asked
    }

    /// When the second removal of `id` is made, the later one of the two.
    pub(super) fn second_at(&self, id: NotificationId) -> Option<Duration> {
        let state = &self.ids[id.number() as usize];
        state.shown.second_at.max(state.scheduled.second_at)
    }

    /// Has the second removals of `id` made now.
    pub(super) fn begin_second(&mut self, id: NotificationId) {
        self.begin_seconds(id, |_| true);
    }

    /// Has the second removals of `id` made whose time `has_come`. Whether there is any.
    fn begin_seconds(&mut self, id: NotificationId, has_come: impl Fn(Duration) -> bool) -> bool {
        let debt = self.next_debt(true);
        let state = self.id(id);
        let mut has_any = false;
        for account in [&mut state.shown, &mut state.scheduled] {
            if account.second_at.take_if(|at| has_come(*at)).is_some() {
                account.debt = debt;
                has_any = true;
            }
        }
        has_any
    }

    /// What is owed for `ids`; `None` for nothing.
    pub(super) fn owed(&self, ids: &[NotificationId]) -> Option<Owed> {
        let debts = |account: fn(&IdState) -> &Account| {
            let debt = |id: &NotificationId| {
                let state = &self.ids[id.number() as usize];
                Some((*id, account(state).debt?))
            };
            ids.iter().filter_map(debt).collect::<Vec<_>>()
        };
        let owed = Owed {
            shown: debts(|state| &state.shown),
            scheduled: debts(|state| &state.scheduled),
        };
        let has_any = !owed.shown.is_empty() || !owed.scheduled.is_empty();
        has_any.then_some(owed)
    }

    /// Files what became of `owed`. A scheduled one that could not be removed can show at any
    /// moment, so what its id has on screen stays owed too.
    pub(super) fn file(
        &mut self,
        owed: &Owed,
        is_unscheduled: bool,
        removal: Option<Removal>,
        now: Duration,
    ) {
        let second_at = second_after(now);
        if is_unscheduled {
            for (id, debt) in &owed.scheduled {
                self.id(*id).scheduled.pay(*debt, false, second_at);
            }
        }
        let Some(removal) = removal else { return };
        for (id, debt) in &owed.shown {
            let state = self.id(*id);
            if state.scheduled.debt.is_none() {
                // A scheduled one that was overtaken can have come on screen since.
                let is_unproved = removal == Removal::Asked || state.scheduled.second_at.is_some();
                state.shown.was_only_asked = removal == Removal::Asked;
                state.shown.pay(*debt, is_unproved, second_at);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn removals_of(&self, id: NotificationId) -> u64 {
        self.ids[id.number() as usize].removals
    }

    pub(super) fn is_owed(&self) -> bool {
        let accounts = self.ids.iter().flat_map(|id| [&id.shown, &id.scheduled]);
        accounts.into_iter().any(|account| account.debt.is_some())
    }

    /// Whether a removal waits for the pace thread.
    pub(super) fn is_due(&self) -> bool {
        self.is_due
    }

    /// Has the pace thread try at once what is owed.
    pub(super) fn hurry(&mut self) {
        self.is_due |= self.is_owed();
    }

    /// Gives what is owed a time for its next try. A sooner one that is planned stays. The waits
    /// double.
    pub(super) fn plan_retry(&mut self, now: Duration) {
        if !self.is_owed() {
            self.retry_at = None;
            self.retry_wait_ms = FIRST_CLEAR_RETRY_MS;
            return;
        }
        let next = now + Duration::from_millis(self.retry_wait_ms.into());
        if self.is_due || self.retry_at.is_some_and(|planned| planned <= next) {
            return;
        }
        self.retry_at = Some(next);
        self.retry_wait_ms = self.retry_wait_ms.saturating_mul(2).min(MAX_CLEAR_RETRY_MS);
    }

    /// The app ends: what is owed or has a second removal gets its last try now.
    pub(super) fn begin_close(&mut self) {
        self.retry_at = None;
        for id in every_id() {
            self.begin_second(id);
        }
        self.hurry();
    }

    /// Whether removals are to be made at `now`.
    pub(super) fn take_due(&mut self, now: Duration) -> bool {
        for id in every_id() {
            self.is_due |= self.begin_seconds(id, |at| at <= now);
        }
        if !self.is_due && self.retry_at.is_none_or(|at| at > now) {
            return false;
        }
        self.is_due = false;
        self.retry_at = None;
        true
    }

    /// When the pace thread has something to do: `ZERO` for now, `None` for never.
    pub(super) fn next_at(&self) -> Option<Duration> {
        if self.is_due {
            return Some(Duration::ZERO);
        }
        let accounts = self.ids.iter().flat_map(|id| [&id.shown, &id.scheduled]);
        let seconds = accounts.filter_map(|account| account.second_at);
        seconds.chain(self.retry_at).min()
    }
}
