//! The threads and the queue of one platform half.
//!
//! A thread starts only when a call waits and none is idle, up to the half's
//! [`concurrency`](PlatformHalf::concurrency), and ends after [`HALF_KEEP_ALIVE_MS`] idle. The
//! queue has the plugin queue's limits (`plugin_native::admits`).
//!
//! One mutex guards everything. A thread checks the queue and decides to wait or end in one step
//! under it, so a push either finds the thread still counted or starts a new one, and no call is
//! left behind. No plugin code, no drop of a call and no call into the bridge runs under the lock.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{Channel, HalfAnswer, HalfCall, HalfReply, PlatformHalf, PluginError};
use framebind_text::unwind::drop_panic_payload;
use zeroize::Zeroize;

use super::{Link, lock};
use crate::plugin_native::admits;

/// How long an idle thread waits for a call before it ends. `IDLE_THREAD_KEEP_ALIVE_MS` in
/// `PluginExecutors.kt` must match.
pub const HALF_KEEP_ALIVE_MS: u32 = 30_000;

const THREAD_NAME: &str = "framebind-plugin";

/// Where a test can hold a thread (see `Pool::park_threads`).
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PoolStep {
    /// Its idle wait timed out, but it still counts as idle.
    TimedOut,
    /// It no longer counts as live, but has not ended yet.
    Retired,
}

#[cfg(test)]
type Park = Arc<dyn Fn(PoolStep) + Send + Sync>;

pub(super) struct Pool {
    shared: Arc<PoolShared>,
}

struct PoolShared {
    half: Arc<dyn PlatformHalf>,
    link: Arc<Link>,
    /// The limit for a reply.
    limit: usize,
    sensitive: bool,
    max_threads: usize,
    keep_alive: Duration,
    state: Mutex<PoolState>,
    /// Signalled when a push claims an idle thread, and at the close.
    work: Condvar,
    /// Receives the replies. It holds the pool weakly, so a half that keeps a `HalfReply` does not
    /// keep its own pool alive.
    answer: HalfAnswer,
    #[cfg(test)]
    seams: Seams,
}

#[derive(Default)]
struct PoolState {
    queue: VecDeque<Queued>,
    bytes: usize,
    /// Threads that were started and have not retired.
    live: usize,
    /// Waiting threads that no push has claimed.
    idle: usize,
    /// Threads that a push has claimed but that have not woken yet.
    claims: usize,
    /// The cancel flag of each call that a thread took and that has no answer yet. The bridge's
    /// `MAX_PENDING_CALLS` limits their number.
    running: HashMap<u64, Arc<AtomicBool>>,
    closed: bool,
}

/// A call that waits for a thread. Its payload is wiped on drop.
pub(super) struct Queued {
    id: u64,
    method: u32,
    payload: Vec<u8>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Queued {
    fn drop(&mut self) {
        self.payload.zeroize();
    }
}

/// What a pool still had when it closed.
pub(super) struct Closed {
    /// Running calls, sorted by id. The half is owed a `cancel` for each.
    pub(super) running: Vec<u64>,
    /// Calls that no thread took, in order. The half is owed an `unrun` for each.
    pub(super) queued: VecDeque<Queued>,
}

/// The result of a cancel.
pub(super) enum Cancelled {
    /// The call was still queued and is removed. The half never sees it.
    Queued,
    /// The call was running. Its flag is set, and the half is owed a `cancel`.
    Running,
    /// The call was answered already.
    Unknown,
}

impl Pool {
    /// A pool without threads. The caller has checked `max_threads`.
    pub(super) fn new(
        half: Arc<dyn PlatformHalf>,
        channel: Channel,
        link: Arc<Link>,
        max_threads: usize,
        keep_alive: Duration,
    ) -> Pool {
        let shared = Arc::new_cyclic(|pool: &Weak<PoolShared>| {
            let pool = pool.clone();
            let answer: HalfAnswer = Arc::new(move |id, result| answer_through(&pool, id, result));
            PoolShared {
                half,
                link,
                limit: channel.message_limit(),
                sensitive: channel.is_sensitive(),
                max_threads,
                keep_alive,
                state: Mutex::default(),
                work: Condvar::new(),
                answer,
                #[cfg(test)]
                seams: Seams::default(),
            }
        });
        Pool { shared }
    }

    pub(super) fn half(&self) -> &Arc<dyn PlatformHalf> {
        &self.shared.half
    }

    /// Queues a call, and starts a thread if none is idle and there is room. The call is answered
    /// `Busy` if the queue is full or if there is no thread and the OS refuses one. After
    /// [`close`](Pool::close) it is dropped, since the bridge has already ended it.
    pub(super) fn push(&self, id: u64, method: u32, payload: Vec<u8>) {
        let queued = Queued {
            id,
            method,
            payload,
            cancelled: Arc::default(),
        };
        let mut state = self.shared.lock();
        if state.closed {
            drop(state);
            drop(queued);
            return;
        }
        let len = queued.payload.len();
        if !admits(state.queue.len(), state.bytes, len) {
            drop(state);
            drop(queued);
            self.shared.link.reply(id, Err(PluginError::Busy));
            return;
        }
        state.bytes += len;
        state.queue.push_back(queued);
        if state.idle > 0 {
            // Claimed under the lock, so that the next push does not count on the same thread.
            state.idle -= 1;
            state.claims += 1;
            self.shared.work.notify_one();
            return;
        }
        if state.live >= self.shared.max_threads {
            // Every live thread checks the queue under the lock before it waits or retires.
            return;
        }
        state.live += 1;
        drop(state);
        self.start_thread();
    }

    /// Starts a thread that is already counted as live. If the OS refuses and no other thread
    /// lives, all queued calls are answered `Busy`.
    ///
    /// The whole body runs in `catch_unwind`, including the drop of `PoolShared`: it may drop the
    /// half, whose `Drop` is plugin code.
    fn start_thread(&self) {
        let shared = Arc::clone(&self.shared);
        let body = move || {
            shared.work_until_retired();
            drop(shared);
        };
        let started = self.spawn_os_thread(move || {
            if let Err(panic) = catch_unwind(AssertUnwindSafe(body)) {
                drop_panic_payload(panic);
            }
        });
        let refused = match started {
            Ok(handle) => {
                self.keep_handle(handle);
                return;
            }
            Err(_) => {
                let mut state = self.shared.lock();
                state.live -= 1;
                if state.live > 0 {
                    return;
                }
                state.bytes = 0;
                std::mem::take(&mut state.queue)
            }
        };
        for queued in refused {
            let id = queued.id;
            drop(queued);
            self.shared.link.reply(id, Err(PluginError::Busy));
        }
    }

    /// Tests can make this fail.
    fn spawn_os_thread(
        &self,
        body: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<thread::JoinHandle<()>> {
        #[cfg(test)]
        if self.shared.seams.refuse_starts.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("a test refuses pool threads"));
        }
        thread::Builder::new().name(THREAD_NAME.into()).spawn(body)
    }

    #[cfg(test)]
    fn keep_handle(&self, handle: thread::JoinHandle<()>) {
        lock(&self.shared.seams.handles).push(handle);
    }

    /// Detached: the thread ends by itself.
    #[cfg(not(test))]
    fn keep_handle(&self, handle: thread::JoinHandle<()>) {
        drop(handle);
    }

    /// Cancels a call. A queued one is removed and wiped. A running one gets its flag set, and its
    /// reply will be ignored.
    pub(super) fn cancel(&self, id: u64) -> Cancelled {
        let mut state = self.shared.lock();
        if let Some(at) = state.queue.iter().position(|q| q.id == id) {
            let queued = state.queue.remove(at);
            if let Some(queued) = &queued {
                state.bytes -= queued.payload.len();
                queued.cancelled.store(true, Ordering::SeqCst);
            }
            drop(state);
            drop(queued);
            return Cancelled::Queued;
        }
        match state.running.remove(&id) {
            Some(flag) => {
                flag.store(true, Ordering::SeqCst);
                Cancelled::Running
            }
            None => Cancelled::Unknown,
        }
    }

    /// Refuses later calls, sets the flag of every call and ends the idle threads. Returns the
    /// calls it still had. It waits for no thread.
    pub(super) fn close(&self) -> Closed {
        let (queued, mut running) = {
            let mut state = self.shared.lock();
            state.closed = true;
            state.bytes = 0;
            let running: Vec<u64> = state
                .running
                .drain()
                .map(|(id, flag)| {
                    flag.store(true, Ordering::SeqCst);
                    id
                })
                .collect();
            (std::mem::take(&mut state.queue), running)
        };
        self.shared.work.notify_all();
        for call in &queued {
            call.cancelled.store(true, Ordering::SeqCst);
        }
        running.sort_unstable();
        Closed { running, queued }
    }

    /// Tells the half that a queued call never runs.
    pub(super) fn hand_over_unrun(&self, queued: Queued) -> impl FnOnce() + Send + 'static {
        let shared = Arc::clone(&self.shared);
        move || shared.half.unrun(shared.half_call(queued))
    }
}

impl PoolShared {
    /// A poisoned lock is safe to use: no plugin code runs under it.
    fn lock(&self) -> MutexGuard<'_, PoolState> {
        lock(&self.state)
    }

    /// Runs calls until none has come for the keep-alive time, or the pool is closed.
    fn work_until_retired(&self) {
        let counted = ThreadCounts {
            shared: self,
            place: std::cell::Cell::new(Place::Busy),
        };
        let mut state = self.lock();
        let mut timed_out = false;
        loop {
            if let Some(queued) = state.queue.pop_front() {
                state.bytes -= queued.payload.len();
                state
                    .running
                    .insert(queued.id, Arc::clone(&queued.cancelled));
                drop(state);
                self.run(queued);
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
        self.park_at(PoolStep::Retired);
    }

    /// Waits as an idle thread and returns whether that timed out. Afterwards the thread no longer
    /// counts as idle.
    fn wait_idle<'a>(
        &'a self,
        mut state: MutexGuard<'a, PoolState>,
        place: &std::cell::Cell<Place>,
    ) -> (MutexGuard<'a, PoolState>, bool) {
        state.idle += 1;
        place.set(Place::Idle);
        let (mut state, waited) = self
            .work
            .wait_timeout(state, self.keep_alive)
            .unwrap_or_else(PoisonError::into_inner);
        place.set(Place::Woken);
        #[cfg(test)]
        if waited.timed_out() && self.has_park() {
            // Lets a push in between the timeout and the look at the queue.
            drop(state);
            self.park_at(PoolStep::TimedOut);
            state = self.lock();
        }
        state.leave_idle();
        place.set(Place::Busy);
        (state, waited.timed_out())
    }

    /// Runs a call. If the half panics, dropping the call answers `HALF_FAILED_CODE`, and the
    /// thread goes on.
    fn run(&self, queued: Queued) {
        let call = self.half_call(queued);
        let half = &self.half;
        if let Err(panic) = catch_unwind(AssertUnwindSafe(move || half.call(call))) {
            drop_panic_payload(panic);
        }
    }

    fn half_call(&self, mut queued: Queued) -> HalfCall {
        let reply = HalfReply::new(
            queued.id,
            self.sensitive,
            Arc::clone(&queued.cancelled),
            Arc::clone(&self.answer),
        );
        let payload = std::mem::take(&mut queued.payload);
        HalfCall::new(queued.id, queued.method, self.sensitive, payload, reply)
    }

    /// Passes a reply to the bridge. It is wiped if the call was cancelled or the pool has closed.
    fn answer(&self, id: u64, mut result: Result<Vec<u8>, PluginError>) {
        let known = self.lock().running.remove(&id).is_some();
        if !known {
            super::wipe_result(&mut result);
            return;
        }
        self.link.answer(id, result, self.limit);
    }
}

/// Wipes the reply if the pool is gone.
fn answer_through(pool: &Weak<PoolShared>, id: u64, mut result: Result<Vec<u8>, PluginError>) {
    match pool.upgrade() {
        Some(pool) => pool.answer(id, result),
        None => super::wipe_result(&mut result),
    }
}

impl PoolState {
    /// A woken thread takes a push's claim if there is one, or else stops counting as idle.
    fn leave_idle(&mut self) {
        if self.claims > 0 {
            self.claims -= 1;
        } else {
            self.idle -= 1;
        }
    }
}

#[derive(Clone, Copy)]
enum Place {
    /// Counted as live only.
    Busy,
    /// Counted as idle too.
    Idle,
    /// The wait has ended, but `leave_idle` has not run yet.
    Woken,
    /// Not counted any more.
    Retired,
}

/// Corrects the counts if the thread unwinds, which only happens in tests. If calls wait and
/// another thread is idle, it claims that thread for them.
struct ThreadCounts<'a> {
    shared: &'a PoolShared,
    place: std::cell::Cell<Place>,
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
        if !state.queue.is_empty() && state.idle > 0 {
            state.idle -= 1;
            state.claims += 1;
            self.shared.work.notify_one();
        }
    }
}

/// Counts only, never a payload.
impl fmt::Debug for Pool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.shared.lock();
        f.debug_struct("Pool")
            .field("queued", &state.queue.len())
            .field("queued_bytes", &state.bytes)
            .field("live", &state.live)
            .field("idle", &state.idle)
            .field("running", &state.running.len())
            .field("closed", &state.closed)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
#[derive(Default)]
struct Seams {
    refuse_starts: AtomicBool,
    handles: Mutex<Vec<thread::JoinHandle<()>>>,
    park: Mutex<Option<Park>>,
}

#[cfg(test)]
impl Pool {
    pub(crate) fn live(&self) -> usize {
        self.shared.lock().live
    }

    pub(crate) fn waiting(&self) -> usize {
        self.shared.lock().queue.len()
    }

    pub(crate) fn running(&self) -> usize {
        self.shared.lock().running.len()
    }

    /// Answers `id` as a reply that raced its cancel would.
    pub(crate) fn answer_untracked(&self, id: u64, result: Result<Vec<u8>, PluginError>) {
        self.shared.answer(id, result);
    }

    pub(crate) fn take_handles(&self) -> Vec<thread::JoinHandle<()>> {
        std::mem::take(&mut *lock(&self.shared.seams.handles))
    }

    pub(crate) fn refuse_thread_starts(&self) {
        self.shared
            .seams
            .refuse_starts
            .store(true, Ordering::SeqCst);
    }

    pub(crate) fn park_threads(&self, park: impl Fn(PoolStep) + Send + Sync + 'static) {
        *lock(&self.shared.seams.park) = Some(Arc::new(park));
    }
}

#[cfg(test)]
impl PoolShared {
    fn has_park(&self) -> bool {
        lock(&self.seams.park).is_some()
    }

    /// Calls the test's hook, without its lock.
    fn park_at(&self, step: PoolStep) {
        let park = lock(&self.seams.park).clone();
        if let Some(park) = park {
            park(step);
        }
    }
}
