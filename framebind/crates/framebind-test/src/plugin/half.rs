//! Tests a plugin's [`PlatformHalf`] without a host or an app.
//!
//! [`HalfDriver`] calls the half on the threads and in the order a host uses. A [`CallTicket`]
//! holds the answer to a call, and an [`EventLog`] the events.
//!
//! ```
//! use std::sync::Arc;
//!
//! use framebind_core::plugin::{Channel, HalfCall, PlatformHalf};
//! use framebind_test::plugin::half::HalfDriver;
//!
//! struct Echo;
//!
//! impl PlatformHalf for Echo {
//!     fn channel(&self) -> Channel {
//!         Channel::plain("com.example.echo").max_message(64)
//!     }
//!     fn call(&self, call: HalfCall) {
//!         let echo = call.payload().to_vec();
//!         call.reply(Ok(echo));
//!     }
//! }
//!
//! let driver = HalfDriver::new(Arc::new(Echo));
//! assert_eq!(driver.call(1, vec![7]).answer(), Ok(vec![7]));
//! ```
//!
//! # What it does like a host
//!
//! - It reads `channel` and `concurrency` once. Calls run in arrival order on `concurrency` threads
//!   named `framebind-plugin`. `cancel`, `listen`, `unlisten`, `unrun` and `close` run in order on
//!   one thread named `framebind-plugin-control`.
//! - A call or a reply over the channel's limit is answered [`PluginError::TooLarge`], and an event
//!   over it is dropped.
//! - A call cancelled in the queue never reaches the half. For a running one,
//!   [`HalfCall::is_cancelled`] turns true, then the half's `cancel` runs, and its answer is
//!   dropped.
//! - An event is delivered while the driver listens, even if the half sent it through the
//!   [`HalfEvents`] of an earlier `listen`.
//! - The close answers every pending call with [`PluginError::HostGone`]. Then come `cancel` for
//!   the running calls, `unrun` for the waiting ones, and `close`.
//!
//! # What differs
//!
//! The queues have no limit, so no call is answered `Busy`, and an error's message is not
//! shortened. A hook that panics fails the next [`HalfDriver::wait_for_hooks`], while a host
//! ignores it.
//!
//! A half must also allow for three things that the driver never does:
//!
//! - A host ends a thread that is idle for 30 s, so two calls can run on different threads even at
//!   a concurrency of 1. Set up per-thread state, such as COM on Windows, on every thread.
//! - A host drops a `cancel` when too many wait or when the system refuses a thread. The half then
//!   sees only [`HalfCall::is_cancelled`].
//! - If the system refuses a thread at the close, the half's `close` never runs, and its `Drop` has
//!   to end its work.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SendError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use framebind_core::plugin::{
    Channel, HalfAnswer, HalfCall, HalfEvents, HalfReply, MAX_HALF_THREADS, PlatformHalf,
    PluginError,
};
use framebind_text::unwind::drop_panic_payload;

use super::CALL_TIMEOUT;

/// The names a host gives its threads.
const CALL_THREAD: &str = "framebind-plugin";
const CONTROL_THREAD: &str = "framebind-plugin-control";

type Answer = Result<Vec<u8>, PluginError>;

/// Runs one [`PlatformHalf`] as a host does (see the [module docs](crate::plugin::half)).
///
/// Dropping it closes the half without waiting, so a panic in the half's `close` goes unnoticed. A
/// test of the close calls [`close`](HalfDriver::close) and then
/// [`wait_for_hooks`](HalfDriver::wait_for_hooks). `Debug` prints counts only.
pub struct HalfDriver {
    shared: Arc<Shared>,
}

impl HalfDriver {
    /// Starts a driver for `half`. Keep a clone of the `Arc` to reach the half's fakes.
    ///
    /// # Panics
    ///
    /// When the half's `concurrency` is not 1 to [`MAX_HALF_THREADS`], which a host refuses too, or
    /// when the system refuses a thread.
    pub fn new(half: Arc<dyn PlatformHalf>) -> HalfDriver {
        let channel = half.channel();
        let concurrency = half.concurrency();
        assert!(
            (1..=MAX_HALF_THREADS).contains(&concurrency),
            "a host refuses a half with a concurrency of {concurrency}: it is 1 to {MAX_HALF_THREADS}"
        );
        let shared = Arc::new(Shared {
            channel,
            state: Mutex::default(),
            changed: Condvar::new(),
        });
        // Made first, so that its drop ends the threads if a later one does not start.
        let driver = HalfDriver {
            shared: Arc::clone(&shared),
        };
        for _ in 0..concurrency {
            let (shared, half) = (Arc::clone(&shared), Arc::clone(&half));
            start_thread(CALL_THREAD, move || shared.run_calls(half.as_ref()));
        }
        start_thread(CONTROL_THREAD, move || shared.run_hooks(half.as_ref()));
        driver
    }

    /// Queues a call of `method` with `payload`. The ticket gets its answer.
    pub fn call(&self, method: u32, payload: Vec<u8>) -> CallTicket {
        let (answer_to, answers) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let sensitive = self.shared.channel.is_sensitive();
        let mut state = self.shared.lock();
        state.last_id += 1;
        let id = state.last_id;
        let ticket = CallTicket { id, answers };
        let refusal = if state.closed {
            Some(PluginError::HostGone)
        } else if payload.len() > self.shared.channel.message_limit() {
            Some(PluginError::TooLarge)
        } else {
            None
        };
        if let Some(error) = refusal {
            drop(state);
            wipe(payload);
            // The ticket holds the receiver, so this cannot fail.
            let _ = answer_to.send(Err(error));
            return ticket;
        }
        let shared = Arc::clone(&self.shared);
        let answer: HalfAnswer = Arc::new(move |id, result| shared.answer(id, result));
        let reply = HalfReply::new(id, sensitive, Arc::clone(&cancelled), answer);
        let call = HalfCall::new(id, method, sensitive, payload, reply);
        state.queue.push_back(call);
        state.pending.insert(
            id,
            Pending {
                cancelled,
                is_taken: false,
                answer_to,
            },
        );
        drop(state);
        self.shared.changed.notify_all();
        ticket
    }

    /// Cancels `ticket`'s call. One that still waits never reaches the half, and one that the half
    /// has gets the half's `cancel`. No answer comes after this returns.
    ///
    /// An answer that came earlier stays in the ticket.
    pub fn cancel(&self, ticket: &CallTicket) {
        let id = ticket.id;
        let mut state = self.shared.lock();
        let Some(pending) = state.pending.remove(&id) else {
            return;
        };
        pending.cancelled.store(true, Ordering::SeqCst);
        let queued = if pending.is_taken {
            state.hooks.push_back(Hook::Cancel(id));
            None
        } else {
            let at = state.queue.iter().position(|call| call.id() == id);
            at.and_then(|at| state.queue.remove(at))
        };
        drop(state);
        self.shared.changed.notify_all();
        drop(queued);
    }

    /// Queues the half's `listen`, as when the app's first listener arrives, and records the events
    /// from now on. After the close it does nothing.
    ///
    /// # Panics
    ///
    /// When the driver already listens. A host calls `listen` once, until the last listener leaves.
    pub fn listen(&self) -> EventLog {
        let (event_to, events) = mpsc::channel();
        let log = EventLog { events };
        let shared = Arc::clone(&self.shared);
        let sender = HalfEvents::new(Arc::new(move |event, payload| shared.emit(event, payload)));
        let mut state = self.shared.lock();
        if state.closed {
            return log;
        }
        let listens = state.log.is_some();
        if !listens {
            state.log = Some(event_to);
            state.hooks.push_back(Hook::Listen(sender));
        }
        drop(state);
        assert!(!listens, "the driver listens already: a host listens once");
        self.shared.changed.notify_all();
        log
    }

    /// Queues the half's `unlisten`, as when the app's last listener leaves. Later events are
    /// dropped. After the close it does nothing.
    ///
    /// # Panics
    ///
    /// When the driver does not listen.
    pub fn unlisten(&self) {
        let mut state = self.shared.lock();
        if state.closed {
            return;
        }
        let ended = state.log.take();
        if ended.is_some() {
            state.hooks.push_back(Hook::Unlisten);
        }
        drop(state);
        assert!(ended.is_some(), "the driver does not listen");
        self.shared.changed.notify_all();
    }

    /// Closes the half as a host that ends does. Pending calls are answered
    /// [`PluginError::HostGone`]. The half gets `cancel` for each call it has, `unrun` for each
    /// that no thread took, and then `close`. As with a host, no `unlisten` comes first.
    pub fn close(&self) {
        let mut state = self.shared.lock();
        if state.closed {
            return;
        }
        state.closed = true;
        state.log = None;
        let queued = std::mem::take(&mut state.queue);
        let mut ended: Vec<(u64, Pending)> = state.pending.drain().collect();
        ended.sort_unstable_by_key(|(id, _)| *id);
        for (id, pending) in &ended {
            pending.cancelled.store(true, Ordering::SeqCst);
            if pending.is_taken {
                state.hooks.push_back(Hook::Cancel(*id));
            }
        }
        state.hooks.extend(queued.into_iter().map(Hook::Unrun));
        state.hooks.push_back(Hook::Close);
        drop(state);
        self.shared.changed.notify_all();
        for (_, pending) in ended {
            // The test may have dropped the ticket.
            let _ = pending.answer_to.send(Err(PluginError::HostGone));
        }
    }

    /// Waits until the half's `call` has returned for every call. A reply that the half kept can
    /// still come later.
    ///
    /// # Panics
    ///
    /// After 10 s.
    pub fn wait_for_calls(&self) {
        drop(self.shared.wait_while(
            |state| !state.queue.is_empty() || state.running > 0,
            "a call did not return",
        ));
    }

    /// Waits until every queued `cancel`, `listen`, `unlisten`, `unrun` and `close` has returned.
    ///
    /// # Panics
    ///
    /// When one of them panicked since the last wait, and after 10 s.
    pub fn wait_for_hooks(&self) {
        let mut state = self.shared.wait_while(
            |state| !state.hooks.is_empty() || state.in_hook,
            "a hook did not return",
        );
        let failed = state.failed_hook.take();
        drop(state);
        if let Some(hook) = failed {
            panic!("the half's `{hook}` panicked");
        }
    }
}

impl Drop for HalfDriver {
    fn drop(&mut self) {
        self.close();
    }
}

impl fmt::Debug for HalfDriver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.shared.lock();
        f.debug_struct("HalfDriver")
            .field("pending", &state.pending.len())
            .field("hooks", &state.hooks.len())
            .field("listens", &state.log.is_some())
            .field("closed", &state.closed)
            .finish_non_exhaustive()
    }
}

/// A call given to the half, which receives its answer.
#[derive(Debug)]
pub struct CallTicket {
    id: u64,
    answers: Receiver<Answer>,
}

impl CallTicket {
    /// The call's id, as the half's `cancel` gets it.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Waits for the answer. A test that counts unwiped blocks wipes the bytes of a sensitive
    /// channel itself.
    ///
    /// # Panics
    ///
    /// When the call was cancelled, when the answer was already taken, and after 10 s.
    pub fn answer(&self) -> Result<Vec<u8>, PluginError> {
        match self.answers.recv_timeout(CALL_TIMEOUT) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => panic!("the half did not answer the call"),
            Err(RecvTimeoutError::Disconnected) => {
                panic!("the call was cancelled, or its answer was taken: it has no answer")
            }
        }
    }

    /// The answer if it is there, without waiting. `None` for a cancelled call.
    pub fn try_answer(&self) -> Option<Result<Vec<u8>, PluginError>> {
        self.answers.try_recv().ok()
    }
}

/// The events the half sent since one [`HalfDriver::listen`], in order, until the driver's
/// `unlisten` or close.
#[derive(Debug)]
pub struct EventLog {
    events: Receiver<SentEvent>,
}

impl EventLog {
    /// Waits for the next event and takes it out of the log.
    ///
    /// # Panics
    ///
    /// When the driver stopped listening and no event is left, and after 10 s.
    pub fn wait_next(&self) -> SentEvent {
        self.events
            .recv_timeout(CALL_TIMEOUT)
            .expect("the half sends an event")
    }

    /// Takes every event that has come so far, without waiting.
    pub fn take(&self) -> Vec<SentEvent> {
        self.events.try_iter().collect()
    }
}

/// One event of a half. `Debug` shows the payload's length, never its bytes.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SentEvent {
    /// The event number, as the plugin defines it.
    pub event: u32,
    /// The encoded payload.
    pub payload: Vec<u8>,
}

impl SentEvent {
    /// An event to compare with.
    pub const fn new(event: u32, payload: Vec<u8>) -> SentEvent {
        SentEvent { event, payload }
    }
}

impl fmt::Debug for SentEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SentEvent")
            .field("event", &self.event)
            .field("payload_len", &self.payload.len())
            .finish()
    }
}

/// What the driver, its threads, and the half's replies and events share. It holds no half, so a
/// half that keeps a reply does not keep itself alive.
///
/// None of the half's code runs under the lock. Answers and events are sent under it, so none
/// arrives after the `cancel`, `unlisten` or `close` that ends it has returned.
struct Shared {
    channel: Channel,
    state: Mutex<State>,
    /// Notified of every change of `state`.
    changed: Condvar,
}

#[derive(Default)]
struct State {
    last_id: u64,
    /// The calls that no thread has taken.
    queue: VecDeque<HalfCall>,
    /// The calls not yet answered, cancelled or closed.
    pending: HashMap<u64, Pending>,
    /// How many of the half's `call`s are running.
    running: usize,
    hooks: VecDeque<Hook>,
    in_hook: bool,
    /// The first hook that panicked since the last wait.
    failed_hook: Option<&'static str>,
    /// Set while the driver listens.
    log: Option<Sender<SentEvent>>,
    closed: bool,
}

struct Pending {
    cancelled: Arc<AtomicBool>,
    /// A thread took the call out of the queue.
    is_taken: bool,
    answer_to: Sender<Answer>,
}

/// Work for the control thread.
enum Hook {
    Cancel(u64),
    Listen(HalfEvents),
    Unlisten,
    Unrun(HalfCall),
    Close,
}

impl Hook {
    fn name(&self) -> &'static str {
        match self {
            Hook::Cancel(_) => "cancel",
            Hook::Listen(_) => "listen",
            Hook::Unlisten => "unlisten",
            Hook::Unrun(_) => "unrun",
            Hook::Close => "close",
        }
    }

    fn run(self, half: &dyn PlatformHalf) {
        match self {
            Hook::Cancel(id) => half.cancel(id),
            Hook::Listen(events) => half.listen(events),
            Hook::Unlisten => half.unlisten(),
            Hook::Unrun(call) => half.unrun(call),
            Hook::Close => half.close(),
        }
    }
}

impl Shared {
    /// None of the half's code runs under the lock, so the state behind a poisoned one is whole.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits while `busy`, then panics with `hung` after [`CALL_TIMEOUT`].
    fn wait_while(&self, busy: impl Fn(&State) -> bool, hung: &str) -> MutexGuard<'_, State> {
        let (state, waited) = self
            .changed
            .wait_timeout_while(self.lock(), CALL_TIMEOUT, |state| busy(state))
            .unwrap_or_else(PoisonError::into_inner);
        if waited.timed_out() {
            drop(state);
            panic!("{hung}");
        }
        state
    }

    /// Runs the calls in order until the close.
    fn run_calls(&self, half: &dyn PlatformHalf) {
        while let Some(call) = self.next_call() {
            // A panic drops the call, and its reply answers `HALF_FAILED_CODE`.
            if let Err(panic) = catch_unwind(AssertUnwindSafe(|| half.call(call))) {
                drop_panic_payload(panic);
            }
            self.lock().running -= 1;
            self.changed.notify_all();
        }
    }

    fn next_call(&self) -> Option<HalfCall> {
        let mut state = self
            .changed
            .wait_while(self.lock(), |state| state.queue.is_empty() && !state.closed)
            .unwrap_or_else(PoisonError::into_inner);
        let call = state.queue.pop_front()?;
        if let Some(pending) = state.pending.get_mut(&call.id()) {
            pending.is_taken = true;
        }
        state.running += 1;
        Some(call)
    }

    /// Runs the hooks in order, up to the close's.
    fn run_hooks(&self, half: &dyn PlatformHalf) {
        while let Some(hook) = self.next_hook() {
            let name = hook.name();
            let ran = catch_unwind(AssertUnwindSafe(|| hook.run(half)));
            let failed = ran.is_err();
            if let Err(panic) = ran {
                drop_panic_payload(panic);
            }
            let mut state = self.lock();
            state.in_hook = false;
            if failed {
                state.failed_hook.get_or_insert(name);
            }
            drop(state);
            self.changed.notify_all();
        }
    }

    /// `None` when the driver has closed and every hook has run.
    fn next_hook(&self) -> Option<Hook> {
        let mut state = self
            .changed
            .wait_while(self.lock(), |state| state.hooks.is_empty() && !state.closed)
            .unwrap_or_else(PoisonError::into_inner);
        let hook = state.hooks.pop_front()?;
        state.in_hook = true;
        Some(hook)
    }

    /// Sends the answer to its ticket, or wipes it if nobody waits for it.
    fn answer(&self, id: u64, result: Answer) {
        let result = match result {
            Ok(bytes) if bytes.len() > self.channel.message_limit() => {
                wipe(bytes);
                Err(PluginError::TooLarge)
            }
            result => result,
        };
        let mut state = self.lock();
        let unsent = match state.pending.remove(&id) {
            Some(pending) => pending.answer_to.send(result).err(),
            None => Some(SendError(result)),
        };
        drop(state);
        if let Some(SendError(Ok(bytes))) = unsent {
            wipe(bytes);
        }
    }

    /// Sends the event to the log, or wipes it if nobody listens.
    fn emit(&self, event: u32, payload: Vec<u8>) {
        let sent = SentEvent { event, payload };
        let is_over = sent.payload.len() > self.channel.message_limit();
        let state = self.lock();
        let unsent = match &state.log {
            Some(log) if !is_over => log.send(sent).err(),
            _ => Some(SendError(sent)),
        };
        drop(state);
        if let Some(SendError(sent)) = unsent {
            wipe(sent.payload);
        }
    }
}

/// Starts a detached thread. It ends after the driver's close.
fn start_thread(name: &str, body: impl FnOnce() + Send + 'static) {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(body)
        .expect("the OS starts a test's thread");
}

/// Wipes bytes that nobody receives, whatever the channel's flag, as a host does. Core wipes the
/// payload of a sensitive call when the call drops, so this drops one.
fn wipe(bytes: Vec<u8>) {
    let cancelled = Arc::new(AtomicBool::new(true));
    let reply = HalfReply::new(0, true, cancelled, Arc::new(|_, _| {}));
    drop(HalfCall::new(0, 0, true, bytes, reply));
}
