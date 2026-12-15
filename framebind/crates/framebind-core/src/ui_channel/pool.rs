//! `spawn`'s bounded pool: at most [`SPAWN_THREADS`] threads, made on demand and ended when
//! idle, taking jobs in push order from one queue of at most [`SPAWN_QUEUE_CAPACITY`].
//!
//! One `Mutex` holds the waiting jobs, the numbers of live and idle threads, the claims pushes
//! made on idle threads, and `closed`; one `Condvar` wakes idle threads. Every decision (take
//! a job, go idle, retire, start a thread) is made under that lock, together with the look at
//! the queue it depends on, so a push racing a thread that retires either finds the thread
//! still counted (and the thread then finds the job) or finds it gone (and starts a thread):
//! no job is stranded, and none overtakes another. No job runs or drops under the lock.

use std::cell::Cell;
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use super::{SPAWN_QUEUE_CAPACITY, SPAWN_THREADS};
use crate::unwind::{drop_panic_payload, keep_first_panic};

/// A job: run once on a pool thread. It may hold secret material: it is never formatted, and a
/// job dropped unrun is dropped once, on the thread that refused or closed it.
pub(crate) type Job = Box<dyn FnOnce() + Send>;

/// How long an idle pool thread waits for a job before it ends.
pub(crate) const SPAWN_KEEP_ALIVE: Duration = Duration::from_secs(30);

/// Where a test may hold a worker (see `SpawnPool::park_workers`).
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkerStep {
    /// Counted idle, about to wait, with the lock held (the test must not block here).
    Idle,
    /// Its wait timed out; still counted idle; the lock is let go while it is held here.
    TimedOut,
    /// Its wait ended by a wake (a claim, the close, or a spurious one), before it takes the
    /// claim or uncounts itself; the lock is let go while it is held here.
    Woken,
    /// It retired (no longer counted live), with no lock held, before its thread exits.
    Retired,
}

#[cfg(test)]
type Park = Arc<dyn Fn(WorkerStep) + Send + Sync>;

/// The pool of one app, held by its inbox. One thread pushes: the type is not `Sync`, so only
/// its owner (the UI thread, through the inbox) can push or close, and pushes never overlap.
/// `start_thread`'s hand-back relies on that. The pool threads hold only `PoolShared`.
pub(crate) struct SpawnPool {
    shared: Arc<PoolShared>,
    _one_pusher: PhantomData<Cell<()>>,
    /// Set by [`SpawnPool::refuse_thread_starts`]: every later thread start is refused.
    #[cfg(test)]
    refuse_starts: Cell<bool>,
}

struct PoolShared {
    state: Mutex<PoolState>,
    /// Wakes idle threads: a push that claims one, and the close.
    work: Condvar,
    /// The name every thread of the pool carries.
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
    /// Threads started that have not retired.
    live: usize,
    /// Threads waiting for a job that no push has claimed.
    idle: usize,
    /// Idle threads claimed by pushes that have not woken: each wakes, takes a claim, and looks
    /// at the queue.
    claims: usize,
    closed: bool,
}

impl SpawnPool {
    /// An empty pool: no thread until the first job.
    pub(crate) fn new() -> SpawnPool {
        SpawnPool::with_limits(SPAWN_THREADS, SPAWN_KEEP_ALIVE)
    }

    pub(crate) fn with_limits(max_threads: usize, keep_alive: Duration) -> SpawnPool {
        SpawnPool::named("framebind-spawn", max_threads, keep_alive)
    }

    /// An empty pool whose threads are named `name`, at most `max_threads` of them, each ended
    /// after `keep_alive` idle.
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

    /// UI thread: queues `job`, behind every job queued before it. Hands it back when the pool
    /// is closed or [`SPAWN_QUEUE_CAPACITY`] jobs wait, or when no thread lives and the OS
    /// refuses to start one.
    pub(crate) fn push(&self, job: Job) -> Result<(), Job> {
        let mut state = self.shared.lock();
        if state.closed || state.jobs.len() >= SPAWN_QUEUE_CAPACITY {
            return Err(job);
        }
        state.jobs.push_back(job);
        if state.idle > 0 {
            // Claimed here, under the lock: the next push does not count on it again.
            state.idle -= 1;
            state.claims += 1;
            self.shared.work.notify_one();
            return Ok(());
        }
        if state.live >= self.shared.max_threads {
            // Every live thread looks at the queue under the lock before it waits or retires.
            return Ok(());
        }
        state.live += 1;
        drop(state);
        self.start_thread()
    }

    /// Starts a pool thread already counted live. If the OS refuses and no other thread lives,
    /// the job just queued (the only one: a pool with no thread has an empty queue) is handed
    /// back; if another lives, the job waits for it.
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

    /// Asks the OS for a named pool thread running `body`. In tests, a pool told to
    /// [refuse](SpawnPool::refuse_thread_starts) gets the OS's refusal instead.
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

    /// Outside tests the thread is detached: it ends by itself when idle or closed.
    #[cfg(not(test))]
    fn keep_handle(&self, handle: thread::JoinHandle<()>) {
        drop(handle);
    }

    /// UI thread (the app's drop): refuses every later push, drops the waiting jobs here,
    /// unrun, and wakes every idle thread, which then ends. It does not wait: a job running
    /// now finishes, and its thread then ends.
    ///
    /// Each waiting job drops in its own `catch_unwind`: when a job's drop panics, the rest
    /// still drop, then the first such panic is re-raised and a later one's payload is dropped
    /// safely.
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

    /// A pool thread's life: take jobs from the front of the queue, wait while none waits, and
    /// end when none waits after the keep-alive (or once the pool is closed). The look at the
    /// queue and the decision to retire are one step under the lock.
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

    /// Waits as an idle thread, up to the keep-alive, and returns whether the wait timed out.
    /// Whichever way it ends, the thread is no longer idle: a push claimed it (it takes the
    /// claim) or it uncounts itself.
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
            // Lets a push in between the wake and the look at the queue.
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
    /// A thread woken from its idle wait stops counting as idle: it takes a push's claim if
    /// one is outstanding (whichever thread the claim woke), or else uncounts itself.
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
    /// Counted live only: running a job or looking at the queue.
    Busy,
    /// Counted idle too, before its wait ends.
    Idle,
    /// Its wait ended; still counted idle (or claimed) until `leave_idle`.
    Woken,
    /// Uncounted: it retired.
    Retired,
}

/// A pool thread's place in the counts, kept right if the thread unwinds. Nothing in the pool
/// unwinds outside tests (`run` catches every job's panic and its payload's); in tests a hook
/// may panic at any step. On an unwind, from whatever place, it takes the thread out of the
/// counts as the place requires (nothing once retired), and if jobs wait and another thread
/// is idle, it claims that one for them. With none idle, the jobs wait for the next push,
/// which then starts a thread.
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

/// Runs a job outside the lock. A panic is caught so the thread lives on for the next job;
/// its payload drops here (the job of `spawn` catches its work's panic itself and hands it on
/// to the UI thread). An abort ends the process and is not the pool's to handle.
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

    /// The join handles of the threads started since the last call.
    pub(crate) fn take_handles(&self) -> Vec<thread::JoinHandle<()>> {
        std::mem::take(&mut *lock(&self.shared.handles))
    }

    /// Makes the OS refuse every later thread start, as when it is out of threads or memory.
    pub(crate) fn refuse_thread_starts(&self) {
        self.refuse_starts.set(true);
    }

    /// Calls `park` at each [`WorkerStep`] a worker reaches.
    pub(crate) fn park_workers(&self, park: impl Fn(WorkerStep) + Send + Sync + 'static) {
        *lock(&self.shared.park) = Some(Arc::new(park));
    }
}

#[cfg(test)]
impl PoolShared {
    fn has_park(&self) -> bool {
        lock(&self.park).is_some()
    }

    /// Calls the test's hook, if any, with its own lock let go first.
    fn park_at(&self, step: WorkerStep) {
        let park = lock(&self.park).clone();
        if let Some(park) = park {
            park(step);
        }
    }
}
