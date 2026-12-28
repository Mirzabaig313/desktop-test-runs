//! `spawn`'s bounded pool. Threads start on demand, take jobs in push order from one queue and end
//! when idle.
//!
//! Every decision (take a job, go idle, retire, start a thread) is made under one lock together
//! with the look at the queue it depends on. A push that races a retiring thread therefore never
//! strands its job. No job runs or drops under the lock.

use std::cell::Cell;
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use super::{SPAWN_QUEUE_CAPACITY, SPAWN_THREADS};
use crate::unwind::{drop_panic_payload, keep_first_panic};

/// Runs once on a pool thread. It may hold secrets, so it is never formatted.
pub(crate) type Job = Box<dyn FnOnce() + Send>;

/// How long an idle thread waits for a job before it ends.
pub(crate) const SPAWN_KEEP_ALIVE: Duration = Duration::from_secs(30);

/// Where a test may hold a worker.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkerStep {
    /// Counted idle and about to wait. The lock is held, so the test must not block here.
    Idle,
    /// Its wait timed out, and it still counts as idle. The lock is free.
    TimedOut,
    /// Its wait ended by a wake, before it takes a claim. The lock is free.
    Woken,
    /// No longer counted live, before its thread exits. The lock is free.
    Retired,
}

#[cfg(test)]
type Park = Arc<dyn Fn(WorkerStep) + Send + Sync>;

/// The pool of one app. Not `Sync`, so pushes never overlap, which `start_thread` relies on.
pub(crate) struct SpawnPool {
    shared: Arc<PoolShared>,
    _one_pusher: PhantomData<Cell<()>>,
    #[cfg(test)]
    refuse_starts: Cell<bool>,
}

struct PoolShared {
    state: Mutex<PoolState>,
    /// Wakes idle threads for a push or the close.
    work: Condvar,
    /// The name of every thread of the pool.
    name: &'static str,
    max_threads: usize,
    keep_alive: Duration,
    #[cfg(test)]
    handles: Mutex<Vec<thread::JoinHandle<()>>>,
    #[cfg(test)]
    park: Mutex<Option<Park>>,
}

#[derive(Default)]
struct PoolState {
    jobs: VecDeque<Job>,
    /// Threads that have started and not retired.
    live: usize,
    /// Threads waiting for a job that no push has claimed.
    idle: usize,
    /// Idle threads that a push has claimed and that have not woken yet.
    claims: usize,
    closed: bool,
}

impl SpawnPool {
    pub(crate) fn new() -> SpawnPool {
        SpawnPool::with_limits(SPAWN_THREADS, SPAWN_KEEP_ALIVE)
    }

    pub(crate) fn with_limits(max_threads: usize, keep_alive: Duration) -> SpawnPool {
        SpawnPool::named("framebind-spawn", max_threads, keep_alive)
    }

    /// A pool of at most `max_threads` threads named `name`, each ending after `keep_alive` idle.
    /// No thread starts before the first job.
    pub(crate) fn named(name: &'static str, max_threads: usize, keep_alive: Duration) -> SpawnPool {
        SpawnPool {
            shared: Arc::new(PoolShared {
                state: Mutex::default(),
                work: Condvar::new(),
                name,
                max_threads,
                keep_alive,
                #[cfg(test)]
                handles: Mutex::default(),
                #[cfg(test)]
                park: Mutex::default(),
            }),
            _one_pusher: PhantomData,
            #[cfg(test)]
            refuse_starts: Cell::new(false),
        }
    }

    /// Queues `job`, or hands it back when the pool is closed, the queue is full, or no thread
    /// lives and the OS refuses to start one.
    pub(crate) fn push(&self, job: Job) -> Result<(), Job> {
        let mut state = self.shared.lock();
        if state.closed || state.jobs.len() >= SPAWN_QUEUE_CAPACITY {
            return Err(job);
        }
        state.jobs.push_back(job);
        if state.idle > 0 {
            // Claimed under the lock, so the next push does not count on this thread.
            state.idle -= 1;
            state.claims += 1;
            self.shared.work.notify_one();
            return Ok(());
        }
        if state.live >= self.shared.max_threads {
            // Every live thread looks at the queue again before it waits or retires.
            return Ok(());
        }
        state.live += 1;
        drop(state);
        self.start_thread()
    }

    /// Starts a thread already counted live. If the OS refuses and no other thread lives, hands
    /// back the job just queued, which is then the only one.
    fn start_thread(&self) -> Result<(), Job> {
        let shared = Arc::clone(&self.shared);
        let started = self.spawn_os_thread(move || shared.work_until_retired());
        match started {
            Ok(handle) => {
                self.keep_handle(handle);
                Ok(())
            }
            Err(_) => {
                let mut state = self.shared.lock();
                state.live -= 1;
                match state.live {
                    0 => state.jobs.pop_back().map_or(Ok(()), Err),
                    _ => Ok(()),
                }
            }
        }
    }

    fn spawn_os_thread(
        &self,
        body: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<thread::JoinHandle<()>> {
        #[cfg(test)]
        if self.refuse_starts.get() {
            return Err(std::io::Error::other("a test refuses pool threads"));
        }
        thread::Builder::new()
            .name(self.shared.name.into())
            .spawn(body)
    }

    #[cfg(test)]
    fn keep_handle(&self, handle: thread::JoinHandle<()>) {
        lock(&self.shared.handles).push(handle);
    }

    /// The thread is detached and ends by itself.
    #[cfg(not(test))]
    fn keep_handle(&self, handle: thread::JoinHandle<()>) {
        drop(handle);
    }

    /// Refuses later pushes, drops the waiting jobs and ends the idle threads. Does not wait for
    /// running jobs. If a job's drop panics, the rest still drop, then the first panic is raised.
    pub(crate) fn close(&self) {
        let jobs = {
            let mut state = self.shared.lock();
            state.closed = true;
            std::mem::take(&mut state.jobs)
        };
        self.shared.work.notify_all();
        let mut first = None;
        for job in jobs {
            if let Err(panic) = catch_unwind(AssertUnwindSafe(move || drop(job))) {
                keep_first_panic(&mut first, panic);
            }
        }
        if let Some(panic) = first {
            resume_unwind(panic);
        }
    }
}

impl PoolShared {
    /// A poisoned lock is taken over: no job runs under it, so its state is whole.
    fn lock(&self) -> MutexGuard<'_, PoolState> {
        lock(&self.state)
    }

    /// The body of a pool thread. The look at the queue and the decision to retire are one step
    /// under the lock.
    fn work_until_retired(&self) {
        let counted = ThreadCounts {
            shared: self,
            place: Cell::new(Place::Busy),
        };
        let mut state = self.lock();
        let mut timed_out = false;
        loop {
            if let Some(job) = state.jobs.pop_front() {
                drop(state);
                run(job);
                state = self.lock();
                timed_out = false;
                continue;
            }
            if state.closed || timed_out {
                state.live -= 1;
                counted.place.set(Place::Retired);
                break;
            }
            (state, timed_out) = self.wait_idle(state, &counted.place);
        }
        drop(state);
        #[cfg(test)]
        self.park_at(WorkerStep::Retired);
    }

    /// Waits as an idle thread, up to the keep-alive. Returns whether the wait timed out. The
    /// thread no longer counts as idle afterwards.
    fn wait_idle<'a>(
        &'a self,
        mut state: MutexGuard<'a, PoolState>,
        place: &Cell<Place>,
    ) -> (MutexGuard<'a, PoolState>, bool) {
        state.idle += 1;
        place.set(Place::Idle);
        #[cfg(test)]
        self.park_at(WorkerStep::Idle);
        let (mut state, waited) = self
            .work
            .wait_timeout(state, self.keep_alive)
            .unwrap_or_else(PoisonError::into_inner);
        place.set(Place::Woken);
        #[cfg(test)]
        if self.has_park() {
            drop(state);
            self.park_at(match waited.timed_out() {
                true => WorkerStep::TimedOut,
                false => WorkerStep::Woken,
            });
            state = self.lock();
        }
        state.leave_idle();
        place.set(Place::Busy);
        (state, waited.timed_out())
    }
}

impl PoolState {
    /// Takes a push's claim if one is outstanding, whichever thread it woke, or else uncounts this
    /// thread.
    fn leave_idle(&mut self) {
        if self.claims > 0 {
            self.claims -= 1;
        } else {
            self.idle -= 1;
        }
    }
}

/// Where a pool thread stands in the counts.
#[derive(Clone, Copy)]
enum Place {
    /// Counted live only.
    Busy,
    /// Counted idle too.
    Idle,
    /// Its wait ended, but it is still counted idle or claimed until `leave_idle`.
    Woken,
    /// Not counted.
    Retired,
}

/// Keeps the counts right if a thread unwinds, which only a test's hook can cause. If jobs wait and
/// another thread is idle, it claims that one for them.
struct ThreadCounts<'a> {
    shared: &'a PoolShared,
    place: Cell<Place>,
}

impl Drop for ThreadCounts<'_> {
    fn drop(&mut self) {
        if !thread::panicking() {
            return;
        }
        let place = self.place.get();
        if matches!(place, Place::Retired) {
            return;
        }
        let mut state = self.shared.lock();
        state.live -= 1;
        match place {
            Place::Idle => state.idle -= 1,
            Place::Woken => state.leave_idle(),
            Place::Busy | Place::Retired => {}
        }
        if !state.jobs.is_empty() && state.idle > 0 {
            state.idle -= 1;
            state.claims += 1;
            self.shared.work.notify_one();
        }
    }
}

/// Runs a job outside the lock. A panic is dropped here, so the thread lives on. The job of `spawn`
/// catches its own and hands it to the UI thread.
fn run(job: Job) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(job)) {
        drop_panic_payload(payload);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
impl SpawnPool {
    pub(crate) fn live(&self) -> usize {
        self.shared.lock().live
    }

    pub(crate) fn waiting(&self) -> usize {
        self.shared.lock().jobs.len()
    }

    /// The handles of the threads started since the last call.
    pub(crate) fn take_handles(&self) -> Vec<thread::JoinHandle<()>> {
        std::mem::take(&mut *lock(&self.shared.handles))
    }

    /// Fails every later thread start, as when the OS is out of threads.
    pub(crate) fn refuse_thread_starts(&self) {
        self.refuse_starts.set(true);
    }

    pub(crate) fn park_workers(&self, park: impl Fn(WorkerStep) + Send + Sync + 'static) {
        *lock(&self.shared.park) = Some(Arc::new(park));
    }
}

#[cfg(test)]
impl PoolShared {
    fn has_park(&self) -> bool {
        lock(&self.park).is_some()
    }

    /// Calls the test's hook with the hook's own lock released.
    fn park_at(&self, step: WorkerStep) {
        let park = lock(&self.park).clone();
        if let Some(park) = park {
            park(step);
        }
    }
}
