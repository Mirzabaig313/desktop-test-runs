//! Whose turn it is: one call of the keeper at a time, and one `unlock` beside it, in the whole
//! process.
//!
//! An app can have two engines over one system store: on an iPhone the scene can end and come back
//! in one process, and the first engine's keeper can still work then. So the engines over one type
//! of keeper share one [`Place`], which lives as long as one of them or of their threads.
//!
//! **What waits and what is `Busy`.** A call behind one that somebody waits for waits its turn,
//! until its own cancel or close. A call behind one that nobody waits for any more is `Busy` at
//! once: so a keeper that hangs holds back nobody, and nothing else runs beside it.
//!
//! One lock guards a place. It is held only to read or change it: the keeper, a cancel hook and a
//! reply run with it free. It is never held together with an [`UnlockCancel`]'s or with that of
//! `PLACES`.

use std::any::TypeId;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};

use framebind_core::plugin::{HalfCall, PluginError};

use super::{ErrorCode, UnlockCancel};

/// The places in use, one for each type of keeper. A place that nothing holds is dropped at the
/// next look.
static PLACES: Mutex<Vec<(TypeId, Weak<Place>)>> = Mutex::new(Vec::new());

/// The last number given to an engine.
static LAST_ENGINE: AtomicU64 = AtomicU64::new(0);

/// Where the engines over one system store take their turns.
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

/// The one call of a keeper that is no `unlock`.
#[derive(Default)]
enum Work {
    #[default]
    Free,
    /// The keeper works for `call`, and the host's thread waits.
    Running { job: u64, call: Caller },
    /// The keeper works, and nobody waits: the call was cancelled or ran out of time, or its engine
    /// closed.
    Left,
}

/// The one `unlock`.
struct Unlock {
    call: Caller,
    cancel: UnlockCancel,
}

/// A call, among those of every engine: two hosts can give the same id.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Caller {
    engine: u64,
    id: u64,
}

/// One engine's end of a place.
pub(super) struct Turns {
    place: Arc<Place>,
    /// Which engine this is.
    engine: u64,
    /// Changed under the place's lock.
    is_closed: AtomicBool,
}

/// What `Debug` of the engine shows.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Counts {
    pub(super) is_working: bool,
    pub(super) is_unlocking: bool,
    pub(super) is_closed: bool,
}

impl Place {
    /// The place that every engine over a keeper `K` in this process shares.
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

    /// A poisoned lock is taken over: no code of a keeper's or a host's runs under it, so its state
    /// is whole.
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

    /// Waits while the keeper works for a call that somebody waits for; `Busy` at once behind one
    /// that nobody does.
    pub(super) fn wait_until_free(&self, call: &HalfCall) -> Result<(), PluginError> {
        self.free(call).map(drop)
    }

    /// Takes the turn for `call`, and gives its number. From here on [`end_work`](Self::end_work)
    /// has to come.
    pub(super) fn begin_work(&self, call: &HalfCall) -> Result<u64, PluginError> {
        let mut state = self.free(call)?;
        state.last_job += 1;
        let job = state.last_job;
        let call = self.caller(call.id());
        state.work = Work::Running { job, call };
        Ok(job)
    }

    /// The place while no keeper works.
    fn free(&self, call: &HalfCall) -> Result<MutexGuard<'_, State>, PluginError> {
        let mut state = self.place.lock();
        loop {
            // The host sets the call's flag before it calls `cancel`, which takes this lock: so a
            // cancel is either seen here, or wakes the wait below, or finds the turn taken.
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

    /// Whether somebody still waits for the job.
    pub(super) fn is_wanted(&self, job: u64) -> bool {
        self.place.lock().runs(job)
    }

    /// Waits until the job ended, or was left: its call was cancelled or its engine closed. A job
    /// that was left goes on and keeps the turn until it ends.
    pub(super) fn wait_for_work(&self, job: u64) {
        let mut state = self.place.lock();
        while state.runs(job) {
            state = self.place.wait(state);
        }
    }

    /// The keeper answered.
    pub(super) fn end_work(&self) {
        self.place.lock().work = Work::Free;
        self.place.changed.notify_all();
    }

    /// Takes the turn of the `unlock` for `call`; `None` while another one runs. From here
    /// on [`end_unlock`](Self::end_unlock) has to come.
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

    /// The call `id` was cancelled, and its flag is set. Waits for nothing but the hook of an
    /// `unlock`.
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

    /// Nobody waits any more for the calls that `is_meant` names.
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
    /// Whether the keeper works on the job and somebody waits for it.
    fn runs(&self, number: u64) -> bool {
        matches!(self.work, Work::Running { job, .. } if job == number)
    }
}
