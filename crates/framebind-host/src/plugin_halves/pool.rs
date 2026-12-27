//! One platform half's pool: `framebind-plugin` threads, at most the half's
//! [`concurrency`](PlatformHalf::concurrency) of them, made only when a call waits and no
//! thread of the pool is idle, each ended after [`HALF_KEEP_ALIVE_MS`] idle; one FIFO queue of
//! calls in front of them, bounded as the plugin queue is (`plugin_native::admits`); and the
//! table of calls a thread took that are not answered yet.
//!
//! One `Mutex` guards the queue, its bytes, the counts (live, idle, and the claims pushes made
//! on idle threads), the table and `closed`; one `Condvar` wakes idle threads. Every decision
//! (take a call, go idle, retire, start a thread) is made under that lock together with the look
//! at the queue it depends on, so a push racing a thread that retires either finds the thread
//! still counted (which then takes the call) or finds it gone (and starts a thread): no call is
//! stranded. No half code, no call's drop and no bridge call runs under it, and it is never
//! held with the bridge's lock or a token's lock: a push lets go before it answers `Busy`.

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

use super::Link;
use crate::plugin_native::admits;

/// How long an idle `framebind-plugin` thread waits for a call before it ends: 30 s. Its
/// Kotlin twin is `IDLE_THREAD_KEEP_ALIVE_MS` in `PluginExecutors.kt`.
pub const HALF_KEEP_ALIVE_MS: u32 = 30_000;

/// The name every thread of every half's pool carries.
const THREAD_NAME: &str = "framebind-plugin";

/// Where a test may hold a pool thread (see `Pool::park_threads`).
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PoolStep {
    /// Its idle wait timed out; still counted idle; the lock is let go while it is held here.
    TimedOut,
    /// It retired (no longer counted live), with no lock held, before its thread ends.
    Retired,
}

#[cfg(test)]
type Park = Arc<dyn Fn(PoolStep) + Send + Sync>;

/// One half's pool, held by the host's `Halves`. Its threads hold only `PoolShared`.
pub(super) struct Pool {
    shared: Arc<PoolShared>,
}

struct PoolShared {
    half: Arc<dyn PlatformHalf>,
    link: Arc<Link>,
    /// The half's channel limit, which a reply must fit.
    limit: usize,
    /// The half's channel flag, which every call it runs carries.
    sensitive: bool,
    max_threads: usize,
    keep_alive: Duration,
    state: Mutex<PoolState>,
    /// Wakes idle threads: a push that claims one, and the close.
    work: Condvar,
    /// The host's end of every reply of this pool. It holds the pool weakly, so a half that
    /// keeps a `HalfReply` does not keep its own pool alive.
    answer: HalfAnswer,
    #[cfg(test)]
    seams: Seams,
}

#[derive(Default)]
struct PoolState {
    queue: VecDeque<Queued>,
    /// The payload bytes of the queued calls.
    bytes: usize,
    /// Threads started that have not retired.
    live: usize,
    /// Threads waiting for a call that no push has claimed.
    idle: usize,
    /// Idle threads claimed by pushes that have not woken yet.
    claims: usize,
    /// The calls a thread took whose reply has not answered or dropped: each one's cancel
    /// flag. The bridge keeps each pending, so `MAX_PENDING_CALLS` bounds it.
    running: HashMap<u64, Arc<AtomicBool>>,
    closed: bool,
}

/// A call waiting for a thread. Its payload is wiped when it drops unrun, whatever its flag.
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

/// What a pool had when it closed.
pub(super) struct Closed {
    /// The running calls, in order, whose `cancel` the half is owed.
    pub(super) running: Vec<u64>,
    /// The calls no thread took, in the order they came, whose `unrun` the half is owed.
    pub(super) queued: VecDeque<Queued>,
}

/// What a cancel found.
pub(super) enum Cancelled {
    /// The call waited in the queue: it was taken out, and the half never sees it.
    Queued,
    /// A thread took the call: its flag is set and the half's `cancel` is owed.
    Running,
    /// No such call: answered already, or never this pool's.
    Unknown,
}

impl Pool {
    /// An empty pool for `half`, which declared `channel`, whose replies go through `link`: no
    /// thread until the first call. `max_threads` is the half's concurrency, checked by the
    /// caller.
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

    /// The half this pool runs.
    pub(super) fn half(&self) -> &Arc<dyn PlatformHalf> {
        &self.shared.half
    }

    /// Queues call `id` behind every call queued before it, and starts a thread when none is
    /// idle and fewer than the half's concurrency live. Answers `Busy` (the payload wiped)
    /// when the queue is full by count or bytes (`plugin_native::admits`), or when the OS
    /// refuses a thread and none of the pool lives. After [`close`](Pool::close) the call is
    /// dropped, wiped: the bridge closed first and ended it `HostGone`.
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
            // Claimed here, under the lock: the next push does not count on it again.
            state.idle -= 1;
            state.claims += 1;
            self.shared.work.notify_one();
            return;
        }
        if state.live >= self.shared.max_threads {
            // Every live thread looks at the queue under the lock before it waits or retires.
            return;
        }
        state.live += 1;
        drop(state);
        self.start_thread();
    }

    /// Starts a thread already counted live. If the OS refuses and no thread of the pool
    /// lives, every queued call is answered `Busy`: with no thread none would run.
    ///
    /// The thread's whole body runs in `catch_unwind`, the drop of its `PoolShared` included:
    /// the last reference may be this thread's, and the half's `Drop` is the plugin's code.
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

    /// Asks the OS for a named pool thread running `body`. In tests, a pool told to refuse
    /// gets the OS's refusal instead.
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

    /// Outside tests the thread is detached: it ends by itself when idle or closed.
    #[cfg(not(test))]
    fn keep_handle(&self, handle: thread::JoinHandle<()>) {
        drop(handle);
    }

    /// Cancels call `id`: a queued call is taken out and dropped here (wiped), and the half
    /// never sees it; a running one has its flag set and leaves the table, so its reply
    /// answers nothing.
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

    /// Refuses every later call, sets the flag of every running and every queued call and empties
    /// the table, and wakes every idle thread, which then ends. Returns the calls it had, which the
    /// bridge ended. It waits for no thread.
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

    /// Tells the half that `queued`, which its close returned, never runs.
    pub(super) fn hand_over_unrun(&self, queued: Queued) -> impl FnOnce() + Send + 'static {
        let shared = Arc::clone(&self.shared);
        move || shared.half.unrun(shared.half_call(queued))
    }
}

impl PoolShared {
    /// A poisoned lock is taken over: no half code runs under it, so its state is whole.
    fn lock(&self) -> MutexGuard<'_, PoolState> {
        lock(&self.state)
    }

    /// A pool thread's life: take calls from the front of the queue, wait while none waits,
    /// and end when none waits after the keep-alive (or once the pool is closed). The look at
    /// the queue and the decision to retire are one step under the lock.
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

    /// Waits as an idle thread, up to the keep-alive, and returns whether the wait timed out.
    /// Whichever way it ends the thread is no longer idle: a push claimed it (it takes the
    /// claim) or it uncounts itself.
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

    /// Runs one call outside the lock: builds its reply with this pool's answer and hands the
    /// call to the half. A panic drops the call during the unwind, so its reply answers
    /// `HALF_FAILED_CODE` ("panicked"); the payload is dropped inside a second
    /// `catch_unwind`, and the thread goes on to the next call.
    fn run(&self, queued: Queued) {
        let call = self.half_call(queued);
        let half = &self.half;
        if let Err(panic) = catch_unwind(AssertUnwindSafe(move || half.call(call))) {
            drop_panic_payload(panic);
        }
    }

    /// The call as the half gets it, with this pool's answer.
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

    /// The host's end of one reply: the call leaves the table, then the reply goes to the
    /// bridge through the link. A reply for a call no longer in the table (cancelled, or the
    /// pool closed) is wiped and dropped here; the bridge, which ended that call, would drop
    /// it too.
    fn answer(&self, id: u64, result: Result<Vec<u8>, PluginError>) {
        let mut result = result;
        let known = self.lock().running.remove(&id).is_some();
        if !known {
            super::wipe_result(&mut result);
            return;
        }
        self.link.answer(id, result, self.limit);
    }
}

/// A reply's way to its pool, which may be gone (the host dropped and its threads ended):
/// then the reply is wiped and dropped.
fn answer_through(pool: &Weak<PoolShared>, id: u64, result: Result<Vec<u8>, PluginError>) {
    let mut result = result;
    match pool.upgrade() {
        Some(pool) => pool.answer(id, result),
        None => super::wipe_result(&mut result),
    }
}

impl PoolState {
    /// A thread woken from its idle wait stops counting as idle: it takes a push's claim if one
    /// is outstanding, or else uncounts itself.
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
    /// Counted live only: running a call or looking at the queue.
    Busy,
    /// Counted idle too, before its wait ends.
    Idle,
    /// Its wait ended; still counted idle (or claimed) until `leave_idle`.
    Woken,
    /// Uncounted: it retired.
    Retired,
}

/// A pool thread's place in the counts, kept right if the thread unwinds. Nothing in the pool
/// unwinds outside tests (`run` catches every call's panic and its payload's); in tests a seam
/// may panic. On an unwind it takes the thread out of the counts as its place requires, and if
/// calls wait and another thread is idle, it claims that one for them.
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

/// Counts only: a payload is never printed.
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

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The test seams of one pool, active only when a test sets them.
#[cfg(test)]
#[derive(Default)]
struct Seams {
    refuse_starts: AtomicBool,
    handles: Mutex<Vec<thread::JoinHandle<()>>>,
    park: Mutex<Option<Park>>,
}

#[cfg(test)]
impl Pool {
    /// Threads live now.
    pub(crate) fn live(&self) -> usize {
        self.shared.lock().live
    }

    /// Calls waiting for a thread now.
    pub(crate) fn waiting(&self) -> usize {
        self.shared.lock().queue.len()
    }

    /// Calls a thread took whose reply has not answered.
    pub(crate) fn running(&self) -> usize {
        self.shared.lock().running.len()
    }

    /// The host's end of a reply for `id`, as a reply whose own flag check passed reaches it.
    pub(crate) fn answer_untracked(&self, id: u64, result: Result<Vec<u8>, PluginError>) {
        self.shared.answer(id, result);
    }

    /// The join handles of the threads started since the last call.
    pub(crate) fn take_handles(&self) -> Vec<thread::JoinHandle<()>> {
        std::mem::take(&mut *lock(&self.shared.seams.handles))
    }

    /// Makes the OS refuse every later thread start.
    pub(crate) fn refuse_thread_starts(&self) {
        self.shared
            .seams
            .refuse_starts
            .store(true, Ordering::SeqCst);
    }

    /// Calls `park` at each [`PoolStep`] a thread reaches.
    pub(crate) fn park_threads(&self, park: impl Fn(PoolStep) + Send + Sync + 'static) {
        *lock(&self.shared.seams.park) = Some(Arc::new(park));
    }
}

#[cfg(test)]
impl PoolShared {
    fn has_park(&self) -> bool {
        lock(&self.seams.park).is_some()
    }

    /// Calls the test's hook, if any, with its own lock let go first.
    fn park_at(&self, step: PoolStep) {
        let park = lock(&self.seams.park).clone();
        if let Some(park) = park {
            park(step);
        }
    }
}
