//! Whose turn it is: one call of the keeper at a time, and one `unlock` beside it, in the whole
//! process.
//!
//! An app can have two engines over one system store, for example when an iPhone's scene ends and
//! comes back while the first keeper still works. So the engines over one type of keeper share one
//! [`Place`].
//!
//! A call behind one that somebody waits for waits its turn. A call behind one that nobody waits
//! for any more is `Busy` at once, so a keeper that hangs holds back nobody.
//!
//! The lock of a place is held only to read or change it, never while the keeper, a cancel hook or
//! a reply runs, and never together with the lock of an [`UnlockCancel`] or of `PLACES`.

use std::any::TypeId;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};

use framebind_core::plugin::{HalfCall, PluginError};

use super::{ErrorCode, UnlockCancel};

/// One for each type of keeper. Unused ones are dropped at the next look.
static PLACES: Mutex<Vec<(TypeId, Weak<Place>)>> = Mutex::new(Vec::new());

static LAST_ENGINE: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub(super) struct Place {
    state: Mutex<State>,
    /// Told when a turn ended or was left, a call was cancelled, or an engine closed.
    changed: Condvar,
}

#[derive(Default)]
struct State {
    work: Work,
    unlock: Option<Unlock>,
    last_job: u64,
}

#[derive(Default)]
enum Work {
    #[default]
    Free,
    Running {
        job: u64,
        call: Caller,
    },
    /// The keeper works, and nobody waits: the call was cancelled or ran out of time, or its engine
    /// closed.
    Left,
}

struct Unlock {
    call: Caller,
    cancel: UnlockCancel,
}

/// Two hosts can give the same id.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Caller {
    engine: u64,
    id: u64,
}

pub(super) struct Turns {
    place: Arc<Place>,
    engine: u64,
    /// Changed under the place's lock.
    is_closed: AtomicBool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Counts {
    pub(super) is_working: bool,
    pub(super) is_unlocking: bool,
    pub(super) is_closed: bool,
}

impl Place {
    pub(super) fn of<K: 'static>() -> Arc<Place> {
        let keeper = TypeId::of::<K>();
        let mut places = PLACES.lock().unwrap_or_else(PoisonError::into_inner);
        places.retain(|(_, place)| place.strong_count() > 0);
        let known = places.iter().find(|(known, _)| *known == keeper);
        if let Some(place) = known.and_then(|(_, place)| place.upgrade()) {
            return place;
        }
        let place = Arc::new(Place::default());
        places.push((keeper, Arc::downgrade(&place)));
        place
    }

    /// A poisoned lock is taken over: no code of a keeper or a host runs under it.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Turns {
    pub(super) fn at(place: Arc<Place>) -> Turns {
        Turns {
            place,
            engine: LAST_ENGINE.fetch_add(1, Ordering::Relaxed) + 1,
            is_closed: AtomicBool::new(false),
        }
    }

    /// `Busy` at once behind a call that nobody waits for.
    pub(super) fn wait_until_free(&self, call: &HalfCall) -> Result<(), PluginError> {
        self.free(call).map(drop)
    }

    /// Takes the turn for `call` and gives its number. [`end_work`](Self::end_work) has to follow.
    pub(super) fn begin_work(&self, call: &HalfCall) -> Result<u64, PluginError> {
        let mut state = self.free(call)?;
        state.last_job += 1;
        let job = state.last_job;
        let call = self.caller(call.id());
        state.work = Work::Running { job, call };
        Ok(job)
    }

    fn free(&self, call: &HalfCall) -> Result<MutexGuard<'_, State>, PluginError> {
        let mut state = self.place.lock();
        loop {
            // The host sets the call's flag before it calls `cancel`, which takes this lock. So a
            // cancel is seen here, wakes the wait below, or finds the turn taken.
            if self.is_closed() {
                return Err(PluginError::HostGone);
            }
            if call.is_cancelled() {
                return Err(ErrorCode::Cancelled.into());
            }
            match state.work {
                Work::Free => return Ok(state),
                Work::Left => return Err(ErrorCode::Busy.into()),
                Work::Running { .. } => state = self.place.wait(state),
            }
        }
    }

    pub(super) fn is_wanted(&self, job: u64) -> bool {
        self.place.lock().runs(job)
    }

    /// Waits until the job ended or was left. A job that was left keeps the turn until it ends.
    pub(super) fn wait_for_work(&self, job: u64) {
        let mut state = self.place.lock();
        while state.runs(job) {
            state = self.place.wait(state);
        }
    }

    pub(super) fn end_work(&self) {
        self.place.lock().work = Work::Free;
        self.place.changed.notify_all();
    }

    /// `None` while another `unlock` runs. [`end_unlock`](Self::end_unlock) has to follow.
    pub(super) fn begin_unlock(
        &self,
        call: &HalfCall,
    ) -> Result<Option<UnlockCancel>, PluginError> {
        let mut state = self.place.lock();
        if self.is_closed() {
            return Err(PluginError::HostGone);
        }
        // As in `free`: a cancel is seen here or finds the turn taken.
        if call.is_cancelled() {
            return Err(ErrorCode::Cancelled.into());
        }
        if state.unlock.is_some() {
            return Ok(None);
        }
        let cancel = UnlockCancel::new();
        state.unlock = Some(Unlock {
            call: self.caller(call.id()),
            cancel: cancel.clone(),
        });
        Ok(Some(cancel))
    }

    pub(super) fn end_unlock(&self) {
        let ended = self.place.lock().unlock.take();
        drop(ended);
    }

    /// Waits for nothing but the hook of an `unlock`.
    pub(super) fn cancel(&self, id: u64) {
        let cancelled = self.caller(id);
        self.leave(self.place.lock(), |call| call == cancelled);
    }

    /// No call begins from here on, and nobody waits for one that runs.
    pub(super) fn close(&self) {
        let state = self.place.lock();
        self.is_closed.store(true, Ordering::SeqCst);
        self.leave(state, |call| call.engine == self.engine);
    }

    fn leave(&self, mut state: MutexGuard<'_, State>, is_meant: impl Fn(Caller) -> bool) {
        if matches!(state.work, Work::Running { call, .. } if is_meant(call)) {
            state.work = Work::Left;
        }
        let unlock = state.unlock.as_ref().filter(|unlock| is_meant(unlock.call));
        let cancel = unlock.map(|unlock| unlock.cancel.clone());
        drop(state);
        self.place.changed.notify_all();
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
    }

    pub(super) fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::SeqCst)
    }

    pub(super) fn counts(&self) -> Counts {
        let state = self.place.lock();
        Counts {
            is_working: !matches!(state.work, Work::Free),
            is_unlocking: state.unlock.is_some(),
            is_closed: self.is_closed(),
        }
    }

    fn caller(&self, id: u64) -> Caller {
        Caller {
            engine: self.engine,
            id,
        }
    }
}

impl State {
    fn runs(&self, number: u64) -> bool {
        matches!(self.work, Work::Running { job, .. } if job == number)
    }
}
