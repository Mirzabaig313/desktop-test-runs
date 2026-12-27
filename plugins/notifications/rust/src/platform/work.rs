//! The surface's methods, each on a thread of its own, `framebind-notice-work`, that lives for that
//! one call. The thread that made the call waits for it at most `MAX_SURFACE_CALL_MS`, so a surface
//! that hangs keeps its own thread and nothing else.
//!
//! **A method that hangs** is given up on: it has failed, and what it does later counts as late.
//! The others run beside it. Two things keep them right. A post that hangs holds its id, as a late
//! one does, so no newer one of it can come under it. And a removal that hangs holds every post for
//! `HUNG_REMOVAL_HOLD_MS`, since it could take a newer one away.
//!
//! At most `MAX_HUNG_CALLS` hang at once, and with `MAX_HUNG_BEFORE_POSTS_STOP` only removals are
//! tried. So there are at most `MAX_HUNG_CALLS` threads and one more, and at the close two.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_text::unwind::drop_panic_payload;

use super::shared::Shared;
use super::{NoticeSurface, SurfaceError};
use crate::limits::{
    HUNG_REMOVAL_HOLD_MS, MAX_HUNG_BEFORE_POSTS_STOP, MAX_HUNG_CALLS, MAX_SURFACE_CALL_MS,
};

const WORK_THREAD: &str = "framebind-notice-work";

/// What a method of the surface is run for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Work {
    Removal,
    Post,
    Other,
}

/// A method that runs.
pub(super) struct Job {
    number: u64,
    work: Work,
    /// When nobody waits for it any more.
    give_up_at: Duration,
    is_given_up: bool,
}

impl Job {
    /// Whether a post at `now` could be taken away by this removal, which hangs.
    fn holds_posts(&self, now: Duration) -> bool {
        let hold = Duration::from_millis(HUNG_REMOVAL_HOLD_MS.into());
        self.work == Work::Removal && now < self.give_up_at + hold
    }
}

impl<S: NoticeSurface> Shared<S> {
    /// Runs `method`, which gets the job's number, on a thread of its own, and waits for it. What
    /// `method` owns is dropped before this returns, unless it hangs.
    ///
    /// # Errors
    ///
    /// The method's own, and `Failed` when it panicked or hangs, when those that hang are in its
    /// way, and when the system starts no thread for anything but a removal, which then runs on
    /// this one.
    pub(super) fn on_surface<T: Send + 'static>(
        self: &Arc<Self>,
        work: Work,
        method: impl FnOnce(&S, u64) -> Result<T, SurfaceError> + Send + 'static,
    ) -> Result<T, SurfaceError> {
        let job = self.begin_job(work).ok_or(SurfaceError::Failed)?;
        let result = Arc::new(Mutex::new(Err(SurfaceError::Failed)));
        let shared = Arc::clone(self);
        let filed = Arc::clone(&result);
        let body = move || {
            let ended = EndOfJob {
                shared: &shared,
                job,
            };
            let ran = catch_unwind(AssertUnwindSafe(|| method(&shared.surface, job)));
            match ran {
                Ok(done) => *filed.lock().unwrap_or_else(PoisonError::into_inner) = done,
                Err(panic) => drop_panic_payload(panic),
            }
            drop(ended);
            // The last share of the surface can be this one, and its drop is the surface's code.
            drop(shared);
        };
        if let Err(body) = self.start_work_thread(Box::new(body)) {
            if work != Work::Removal {
                drop(body);
                self.end_job(job);
                return Err(SurfaceError::Failed);
            }
            // Text stays on screen without it. One that hangs then holds this thread.
            run_caught(body);
        }
        self.wait_for_job(job)?;
        let mut result = result.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut *result, Err(SurfaceError::Failed))
    }

    /// # Errors
    ///
    /// `body`, when the system starts no thread.
    fn start_work_thread(&self, body: Body) -> Result<(), Body> {
        #[cfg(test)]
        if self.refuses_thread() {
            return Err(body);
        }
        // A thread that was not started drops what it was given, so it gets a share.
        let shared = Arc::new(Mutex::new(Some(body)));
        let for_thread = Arc::clone(&shared);
        let take = |shared: &Mutex<Option<Body>>| {
            shared.lock().unwrap_or_else(PoisonError::into_inner).take()
        };
        let thread = thread::Builder::new().name(WORK_THREAD.to_owned());
        let started = thread.spawn(move || {
            if let Some(body) = take(&for_thread) {
                run_caught(body);
            }
        });
        match started {
            Ok(_) => Ok(()),
            Err(_) => take(&shared).map_or(Ok(()), Err),
        }
    }

    /// The number of a new job; `None` while those that hang are in its way.
    fn begin_job(&self, work: Work) -> Option<u64> {
        let mut state = self.lock();
        let now = state.clock.now();
        let hung = || state.jobs.iter().filter(|job| job.is_given_up);
        let limit = match work {
            Work::Removal => MAX_HUNG_CALLS,
            Work::Post | Work::Other => MAX_HUNG_BEFORE_POSTS_STOP,
        };
        let is_held = work == Work::Post && hung().any(|job| job.holds_posts(now));
        if hung().count() >= limit || is_held {
            return None;
        }
        state.last_job += 1;
        let job = Job {
            number: state.last_job,
            work,
            give_up_at: now + Duration::from_millis(MAX_SURFACE_CALL_MS.into()),
            is_given_up: false,
        };
        state.jobs.push(job);
        Some(state.last_job)
    }

    /// Waits until the job ended.
    ///
    /// # Errors
    ///
    /// It hangs, and is given up on.
    fn wait_for_job(&self, number: u64) -> Result<(), SurfaceError> {
        let mut state = self.lock();
        loop {
            let now = state.clock.now();
            let Some(job) = state.jobs.iter_mut().find(|job| job.number == number) else {
                return Ok(());
            };
            let end = job.give_up_at;
            if end <= now {
                job.is_given_up = true;
                return Err(SurfaceError::Failed);
            }
            state = self.wait_until(state, Some(end));
        }
    }

    /// Whether nobody waits for the job any more.
    pub(super) fn is_given_up(&self, number: u64) -> bool {
        let state = self.lock();
        let mut jobs = state.jobs.iter();
        jobs.any(|job| job.number == number && job.is_given_up)
    }

    /// The job is over. After one that hung the surface answers again, so what is owed is tried at
    /// once.
    fn end_job(self: &Arc<Self>, number: u64) {
        let mut state = self.lock();
        let at = state.jobs.iter().position(|job| job.number == number);
        let hung = at.is_some_and(|at| state.jobs.swap_remove(at).is_given_up);
        if hung {
            state.debts.hurry();
        }
        drop(state);
        self.changed.notify_all();
        if hung {
            self.wake_pace_thread();
        }
    }
}

/// A job's whole run.
type Body = Box<dyn FnOnce() + Send>;

/// A panic here is one of the surface's drop: `on_surface` catches the method's.
fn run_caught(body: Body) {
    if let Err(panic) = catch_unwind(AssertUnwindSafe(body)) {
        drop_panic_payload(panic);
    }
}

/// Ends its job when it drops, by a panic too.
struct EndOfJob<'a, S: NoticeSurface> {
    shared: &'a Arc<Shared<S>>,
    job: u64,
}

impl<S: NoticeSurface> Drop for EndOfJob<'_, S> {
    fn drop(&mut self) {
        self.shared.end_job(self.job);
    }
}
