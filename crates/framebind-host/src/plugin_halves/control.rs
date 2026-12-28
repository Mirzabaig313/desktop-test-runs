//! The thread that runs the hooks of plugins' halves (`cancel`, `listen`, `unlisten`, `unrun`,
//! `close`), in order and each in `catch_unwind`, so that no plugin code runs on the UI thread or a
//! caller's thread. There is at most one per `Halves`. It starts with the first job and ends after
//! [`HALF_KEEP_ALIVE_MS`](super::HALF_KEEP_ALIVE_MS) idle, or once its queue is empty after the
//! close.
//!
//! One mutex guards the state. The thread checks the queue and decides to end in one step under it,
//! so no job is left behind. No job runs or drops under the lock, and it is never held together
//! with another one.

use std::collections::VecDeque;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{HalfEvents, PlatformHalf};
use framebind_text::unwind::drop_panic_payload;

use super::lock;
use crate::plugin_native::MAX_QUEUED;

const THREAD_NAME: &str = "framebind-plugin-control";

pub(super) enum Job {
    /// A call that the half took was cancelled.
    Cancel(Arc<dyn PlatformHalf>, u64),
    /// The first listener arrived.
    Listen(Arc<dyn PlatformHalf>, HalfEvents),
    /// The last listener left.
    Unlisten(Arc<dyn PlatformHalf>),
    /// The host closed before a thread took the call. Dropping it wipes the call's payload.
    Unrun(Box<dyn FnOnce() + Send>),
    /// The last hook, after the host closed.
    Close(Arc<dyn PlatformHalf>),
}

impl Job {
    /// The job drops here, and its reference to the half with it.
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

pub(super) struct Control {
    shared: Arc<ControlShared>,
}

struct ControlShared {
    state: Mutex<ControlState>,
    /// Signalled for a new job and for the close.
    work: Condvar,
    /// Signalled when `live` turns false.
    ended: Condvar,
    keep_alive: Duration,
    #[cfg(test)]
    handles: Mutex<Vec<thread::JoinHandle<()>>>,
    /// See [`Control::refuse_thread_starts`].
    #[cfg(test)]
    refuse_starts: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    seams: Mutex<Seams>,
}

/// Hooks for the tests, at points that production code passes too.
#[cfg(test)]
#[derive(Default)]
struct Seams {
    /// A close found the thread live and is about to wait.
    in_close_wait: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The thread is marked live but not started yet.
    before_start: Option<Arc<dyn Fn() + Send + Sync>>,
}

#[derive(Default)]
struct ControlState {
    jobs: VecDeque<Job>,
    /// The `Cancel` jobs in `jobs`, at most [`MAX_QUEUED`] before the close.
    cancels: usize,
    /// `Cancel` jobs dropped at the limit. The half still sees `is_cancelled()`.
    dropped_cancels: u64,
    /// The thread was started and has not ended.
    live: bool,
    closed: bool,
    /// The OS refused the thread, so the halves' `close` never runs.
    refused_close: bool,
}

/// How the wait in [`Control::wait_until_ended`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseEnd {
    /// Every job ran, or there was none.
    Ran,
    /// A hook was still running at the time limit.
    Late,
    /// The OS refused the thread, so no half's `close` ran.
    Refused,
}

impl Control {
    /// The thread starts with the first job and ends after `keep_alive` idle.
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

    /// Queues `job` without blocking. A `Cancel` past [`MAX_QUEUED`] is dropped and counted. After
    /// [`close`](Control::close) every job is dropped.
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

    /// Queues `last` as the final jobs and refuses later ones. It does not block. [`MAX_QUEUED`]
    /// does not apply to the cancels in `last`, of which there is one per running call.
    pub(super) fn close(&self, last: Vec<Job>) {
        let mut state = self.shared.lock();
        if state.closed {
            drop(state);
            last.into_iter().for_each(drop_job);
            return;
        }
        state.closed = true;
        // The thread subtracts each cancel that it takes.
        let cancels = last
            .iter()
            .filter(|job| matches!(job, Job::Cancel(..)))
            .count();
        state.cancels += cancels;
        state.jobs.extend(last);
        self.wake_or_start(state);
    }

    /// Call after [`close`](Control::close). Waits at most `bound` until the thread has run its
    /// last job.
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

    /// Wakes the thread, or starts it if there is a job.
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

    /// Starts the thread, which is already marked live. If the OS refuses, the cancels are dropped,
    /// and `Listen` and `Unlisten` wait for the next push. After the close there is no next push,
    /// so every job is dropped.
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

    /// Tests can make this fail.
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

    /// Detached: the thread ends by itself.
    #[cfg(not(test))]
    fn keep_handle(&self, handle: thread::JoinHandle<()>) {
        drop(handle);
    }
}

impl ControlState {
    /// Handles a refused start, and returns the jobs to drop: every `Cancel`, and after the close
    /// every job.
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
    /// A poisoned lock is safe to use: no plugin code runs under it.
    fn lock(&self) -> MutexGuard<'_, ControlState> {
        lock(&self.state)
    }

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

/// Marks the thread as ended if it unwinds, so that a push starts a new one and no close waits for
/// it.
struct LiveFlag<'a> {
    shared: &'a ControlShared,
}

impl Drop for LiveFlag<'_> {
    fn drop(&mut self) {
        self.shared.lock().live = false;
        self.shared.ended.notify_all();
    }
}

/// Runs `step` on the job in `catch_unwind`. The job drops inside it too, since the `Drop` of a
/// half is plugin code.
fn drop_job_after(job: Job, step: fn(Job)) {
    if let Err(panic) = catch_unwind(AssertUnwindSafe(move || step(job))) {
        drop_panic_payload(panic);
    }
}

fn drop_job(job: Job) {
    drop_job_after(job, drop);
}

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
    pub(crate) fn dropped_cancels(&self) -> u64 {
        self.shared.lock().dropped_cancels
    }

    pub(crate) fn take_handles(&self) -> Vec<thread::JoinHandle<()>> {
        std::mem::take(&mut *lock(&self.shared.handles))
    }

    /// Makes the OS refuse later thread starts, or allow them again.
    pub(crate) fn refuse_thread_starts(&self, refuse: bool) {
        self.shared
            .refuse_starts
            .store(refuse, std::sync::atomic::Ordering::SeqCst);
    }

    /// Runs `seam` when a close finds the thread live, before it waits.
    pub(crate) fn seam_in_close_wait(&self, seam: impl Fn() + Send + Sync + 'static) {
        lock(&self.shared.seams).in_close_wait = Some(Arc::new(seam));
    }

    /// Runs `seam` when a thread is marked live, before it starts.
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

    pub(crate) fn queued_jobs(&self) -> usize {
        self.shared.lock().jobs.len()
    }
}
