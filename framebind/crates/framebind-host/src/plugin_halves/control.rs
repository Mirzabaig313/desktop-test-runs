//! The host's `framebind-plugin-control` thread: at most one per `Halves`, made when a job is
//! queued and none runs, ended after [`HALF_KEEP_ALIVE_MS`](super::HALF_KEEP_ALIVE_MS) idle, or
//! once its queue is empty after the host closed. It runs every half's `cancel`, `listen`,
//! `unlisten`, `unrun` and `close`, in arrival order, each in `catch_unwind`, so no half code runs
//! on the UI thread or on a blocking caller's thread. Its Kotlin twin is `plugin-control`.
//!
//! One `Mutex` guards the jobs, the count of queued cancels, whether the thread lives and
//! `closed`; one `Condvar` wakes the thread, and another one the host's close, which waits a
//! bounded time for the thread's end ([`Control::wait_until_ended`]). The look at the queue and
//! the decision to end are one step under that lock, and a push that finds the thread live counts
//! on that look, so no job is stranded. No job runs or drops under the lock, and the lock is never
//! held with a pool's, the bridge's or a token's.

use std::collections::VecDeque;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{HalfEvents, PlatformHalf};
use framebind_text::unwind::drop_panic_payload;

use crate::plugin_native::MAX_QUEUED;

/// The name of the control thread.
const THREAD_NAME: &str = "framebind-plugin-control";

/// One piece of a half's work for the control thread.
pub(super) enum Job {
    /// The half's `cancel(id)`: a call it took was cancelled.
    Cancel(Arc<dyn PlatformHalf>, u64),
    /// The half's `listen(events)`: the first listener arrived.
    Listen(Arc<dyn PlatformHalf>, HalfEvents),
    /// The half's `unlisten()`: the last listener left.
    Unlisten(Arc<dyn PlatformHalf>),
    /// The half's `unrun(call)`: the host closed before a thread took the call. Not run, it wipes
    /// the call's payload.
    Unrun(Box<dyn FnOnce() + Send>),
    /// The half's `close()`, once, after the host closed.
    Close(Arc<dyn PlatformHalf>),
}

impl Job {
    /// Runs the half's hook. The job, and with it a reference to the half, drops here.
    fn run(self) {
        match self {
            Job::Cancel(half, id) => half.cancel(id),
            Job::Listen(half, events) => half.listen(events),
            Job::Unlisten(half) => half.unlisten(),
            Job::Unrun(hand_over) => hand_over(),
            Job::Close(half) => half.close(),
        }
    }
}

/// The control thread of one `Halves`.
pub(super) struct Control {
    shared: Arc<ControlShared>,
}

struct ControlShared {
    state: Mutex<ControlState>,
    /// Wakes the idle thread: a pushed job, and the close.
    work: Condvar,
    /// Wakes the close's wait: `live` turned false, whichever way the thread ended.
    ended: Condvar,
    keep_alive: Duration,
    #[cfg(test)]
    handles: Mutex<Vec<thread::JoinHandle<()>>>,
    /// Set by `Control::refuse_thread_starts`: every later thread start is refused.
    #[cfg(test)]
    refuse_starts: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    seams: Mutex<Seams>,
}

/// The tests' seams, each run at a point production passes too.
#[cfg(test)]
#[derive(Default)]
struct Seams {
    /// A close found the thread live and is about to wait for its end.
    in_close_wait: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The thread is marked live and the OS is about to be asked for it.
    before_start: Option<Arc<dyn Fn() + Send + Sync>>,
}

#[derive(Default)]
struct ControlState {
    jobs: VecDeque<Job>,
    /// The `Cancel` jobs in `jobs`, at most [`MAX_QUEUED`].
    cancels: usize,
    /// `Cancel` jobs dropped at the bound: the call's flag was set already, so the half sees
    /// `is_cancelled()`.
    dropped_cancels: u64,
    /// The thread was started and has not ended.
    live: bool,
    closed: bool,
    /// The OS refused the thread for the last jobs: the halves' `close` never runs.
    refused_close: bool,
}

/// How the wait of a host's close ended ([`Control::wait_until_ended`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseEnd {
    /// Every job ran, each half's `close` among them, or there was none.
    Ran,
    /// The bound passed with a hook still running.
    Late,
    /// The OS refused the thread, so no half's `close` ran.
    Refused,
}

impl Control {
    /// No thread until the first job; the thread ends after `keep_alive` idle.
    pub(super) fn new(keep_alive: Duration) -> Control {
        Control {
            shared: Arc::new(ControlShared {
                state: Mutex::default(),
                work: Condvar::new(),
                ended: Condvar::new(),
                keep_alive,
                #[cfg(test)]
                handles: Mutex::default(),
                #[cfg(test)]
                refuse_starts: std::sync::atomic::AtomicBool::new(false),
                #[cfg(test)]
                seams: Mutex::default(),
            }),
        }
    }

    /// Queues `job` behind every job queued before it. A `Cancel` that finds [`MAX_QUEUED`]
    /// cancels waiting is dropped and counted; a listen, unlisten or close is always queued.
    /// After [`close`](Control::close) a job is dropped. Never blocks on the thread.
    pub(super) fn push(&self, job: Job) {
        let mut state = self.shared.lock();
        if state.closed {
            drop(state);
            drop_job(job);
            return;
        }
        if matches!(job, Job::Cancel(..)) {
            if state.cancels >= MAX_QUEUED {
                state.dropped_cancels = state.dropped_cancels.saturating_add(1);
                drop(state);
                drop_job(job);
                return;
            }
            state.cancels += 1;
        }
        state.jobs.push_back(job);
        self.wake_or_start(state);
    }

    /// Queues `last` (the owed cancels, the calls that never ran, then each half's close), refuses
    /// every later job, and lets the thread end once its queue is empty. It waits for no thread.
    /// The owed cancels are queued whatever [`MAX_QUEUED`] says: one per running call, which the
    /// bridge's `MAX_PENDING_CALLS` bounds.
    pub(super) fn close(&self, last: Vec<Job>) {
        let mut state = self.shared.lock();
        if state.closed {
            drop(state);
            last.into_iter().for_each(drop_job);
            return;
        }
        state.closed = true;
        // The owed cancels count as any queued cancel does: the thread uncounts each it takes.
        let cancels = last
            .iter()
            .filter(|job| matches!(job, Job::Cancel(..)))
            .count();
        state.cancels += cancels;
        state.jobs.extend(last);
        self.wake_or_start(state);
    }

    /// After [`close`](Control::close): waits at most `bound` until the thread ran its last job
    /// and ended. It returns at once when no thread lives: no job was queued, or the OS refused the
    /// thread. A job that panics ends as one that returns.
    pub(super) fn wait_until_ended(&self, bound: Duration) -> CloseEnd {
        #[cfg(test)]
        self.at_close_wait();
        let state = self.shared.lock();
        let (state, _) = self
            .shared
            .ended
            .wait_timeout_while(state, bound, |state| state.live)
            .unwrap_or_else(PoisonError::into_inner);
        match (state.live, state.refused_close) {
            (true, _) => CloseEnd::Late,
            (false, true) => CloseEnd::Refused,
            (false, false) => CloseEnd::Ran,
        }
    }

    /// Wakes the thread when it lives (it looks at the queue under the lock before it waits
    /// or ends), or starts it.
    fn wake_or_start(&self, mut state: MutexGuard<'_, ControlState>) {
        if state.live {
            drop(state);
            self.shared.work.notify_one();
            return;
        }
        if state.jobs.is_empty() {
            return;
        }
        state.live = true;
        drop(state);
        self.start_thread();
    }

    /// Starts the thread, already marked live. When the OS refuses, the queued `Cancel` jobs
    /// are dropped and counted (each call's flag is set already, so the half sees
    /// `is_cancelled()`), and the `Listen` and `Unlisten` jobs stay queued, in order, for the
    /// next push to start a thread for; once closed no push comes, and every job is dropped
    /// here, the halves' `close` with them.
    fn start_thread(&self) {
        let shared = Arc::clone(&self.shared);
        let started = self.spawn_os_thread(move || shared.work_until_done());
        match started {
            Ok(handle) => self.keep_handle(handle),
            Err(_) => {
                let dropped = self.shared.lock().refused_start();
                self.shared.ended.notify_all();
                dropped.into_iter().for_each(drop_job);
            }
        }
    }

    /// Asks the OS for the named thread running `body`. In tests, a control told to refuse
    /// gets the OS's refusal instead.
    fn spawn_os_thread(
        &self,
        body: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<thread::JoinHandle<()>> {
        #[cfg(test)]
        self.at_start();
        #[cfg(test)]
        if self
            .shared
            .refuse_starts
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(std::io::Error::other("a test refuses the control thread"));
        }
        thread::Builder::new().name(THREAD_NAME.into()).spawn(body)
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
}

impl ControlState {
    /// After a refused thread start: no thread lives. Takes out the jobs to drop: every
    /// `Cancel` (counted as dropped), and once closed every job.
    fn refused_start(&mut self) -> VecDeque<Job> {
        self.live = false;
        let jobs = std::mem::take(&mut self.jobs);
        if self.closed {
            self.refused_close = true;
            self.cancels = 0;
            return jobs;
        }
        let (cancels, kept): (VecDeque<Job>, VecDeque<Job>) = jobs
            .into_iter()
            .partition(|job| matches!(job, Job::Cancel(..)));
        self.jobs = kept;
        self.cancels = 0;
        self.dropped_cancels = self
            .dropped_cancels
            .saturating_add(u64::try_from(cancels.len()).unwrap_or(u64::MAX));
        cancels
    }
}

impl ControlShared {
    /// A poisoned lock is taken over: no half code runs under it, so its state is whole.
    fn lock(&self) -> MutexGuard<'_, ControlState> {
        lock(&self.state)
    }

    /// The thread's life: run jobs in order, wait while none waits, and end when none waits
    /// after the keep-alive, or once closed.
    fn work_until_done(&self) {
        let live = LiveFlag { shared: self };
        let mut state = self.lock();
        let mut timed_out = false;
        loop {
            if let Some(job) = state.jobs.pop_front() {
                if matches!(job, Job::Cancel(..)) {
                    state.cancels -= 1;
                }
                drop(state);
                drop_job_after(job, Job::run);
                state = self.lock();
                timed_out = false;
                continue;
            }
            if state.closed || timed_out {
                state.live = false;
                break;
            }
            let (next, waited) = self
                .work
                .wait_timeout(state, self.keep_alive)
                .unwrap_or_else(PoisonError::into_inner);
            state = next;
            timed_out = waited.timed_out();
        }
        drop(state);
        self.ended.notify_all();
        std::mem::forget(live);
    }
}

/// Marks the thread ended if it unwinds, so the next push starts another and no close waits for
/// it. Nothing here unwinds outside tests: every job runs in `catch_unwind`.
struct LiveFlag<'a> {
    shared: &'a ControlShared,
}

impl Drop for LiveFlag<'_> {
    fn drop(&mut self) {
        self.shared.lock().live = false;
        self.shared.ended.notify_all();
    }
}

/// Runs `job` with `step` in `catch_unwind`; the job drops inside it too, since it holds a
/// half, whose `Drop` is the plugin's code. A panic is ignored, as Kotlin ignores a throwing
/// hook, and its payload is dropped inside a second `catch_unwind`.
fn drop_job_after(job: Job, step: fn(Job)) {
    if let Err(panic) = catch_unwind(AssertUnwindSafe(move || step(job))) {
        drop_panic_payload(panic);
    }
}

/// Drops a job unrun, its half's `Drop` caught as a run is.
fn drop_job(job: Job) {
    drop_job_after(job, drop);
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Counts only.
impl fmt::Debug for Control {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.shared.lock();
        f.debug_struct("Control")
            .field("jobs", &state.jobs.len())
            .field("dropped_cancels", &state.dropped_cancels)
            .field("live", &state.live)
            .field("closed", &state.closed)
            .finish()
    }
}

#[cfg(test)]
impl Control {
    /// `Cancel` jobs dropped at the bound so far.
    pub(crate) fn dropped_cancels(&self) -> u64 {
        self.shared.lock().dropped_cancels
    }

    /// The join handles of the threads started since the last call.
    pub(crate) fn take_handles(&self) -> Vec<thread::JoinHandle<()>> {
        std::mem::take(&mut *lock(&self.shared.handles))
    }

    /// Makes the OS refuse every later thread start (`true`) or allow it again (`false`).
    pub(crate) fn refuse_thread_starts(&self, refuse: bool) {
        self.shared
            .refuse_starts
            .store(refuse, std::sync::atomic::Ordering::SeqCst);
    }

    /// Runs `seam` each time a close finds the thread live, before it waits for its end.
    pub(crate) fn seam_in_close_wait(&self, seam: impl Fn() + Send + Sync + 'static) {
        lock(&self.shared.seams).in_close_wait = Some(Arc::new(seam));
    }

    /// Runs `seam` each time a thread is marked live, before the OS is asked for it.
    pub(crate) fn seam_before_start(&self, seam: impl Fn() + Send + Sync + 'static) {
        lock(&self.shared.seams).before_start = Some(Arc::new(seam));
    }

    fn at_close_wait(&self) {
        let seam = lock(&self.shared.seams).in_close_wait.clone();
        if let Some(seam) = seam.filter(|_| self.shared.lock().live) {
            seam();
        }
    }

    fn at_start(&self) {
        let seam = lock(&self.shared.seams).before_start.clone();
        if let Some(seam) = seam {
            seam();
        }
    }

    /// Jobs queued now.
    pub(crate) fn queued_jobs(&self) -> usize {
        self.shared.lock().jobs.len()
    }
}
