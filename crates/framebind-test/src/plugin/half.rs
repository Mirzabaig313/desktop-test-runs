//! A driver that runs one [`PlatformHalf`] with no host and no app, for the tests of a plugin's
//! platform half: [`HalfDriver`] gives the half the threads and the order a host gives it, and
//! hands the test its answers ([`CallTicket`]) and its events ([`EventLog`]).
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
//! What it does as `framebind-host`'s router of halves (`plugin_halves`) does:
//!
//! - `channel` and `concurrency` are read once each, on the thread that makes the driver. Calls
//!   run on `concurrency` threads named `framebind-plugin`, taken in arrival order; `cancel`,
//!   `listen`, `unlisten` and `close` run on one thread named `framebind-plugin-control`, in the
//!   order the test asks for them. The driver's methods wait for neither, but the ones named
//!   `wait_`.
//! - A call, a reply or an event over the channel's limit is not passed on: the call and the
//!   reply are answered [`PluginError::TooLarge`], the event is dropped.
//! - A cancelled call that waits for a thread never reaches the half. One that runs has its flag
//!   set before the half's `cancel`, and its answer is dropped.
//! - An event goes to the test while the driver listens, whichever listen's
//!   [`HalfEvents`] sent it: a half that sends an event of an ended listen is caught by the next
//!   listen's log.
//! - The close ends every pending call [`PluginError::HostGone`], then runs the running calls'
//!   `cancel`, the half's `unrun` for each call that waited, and the half's `close`.
//!
//! What differs: the threads start with the driver and end with its close, so there is no idle
//! end; no queue has a bound, so no call is answered `Busy`; an error's message is handed over
//! whole; and a hook that panics fails the test's next [`HalfDriver::wait_for_hooks`], where a
//! host ignores it. Three things a host does that the driver never shows, which a half allows for:
//!
//! - A host's thread ends after 30 s idle, so two calls, or two hooks, can run on different
//!   threads even at a concurrency of 1. A half that sets a thread up once (COM on Windows) sets
//!   up each thread it is called on.
//! - A host drops a `cancel` when 1,024 of them wait, or when the OS refuses the control thread:
//!   the half then sees only [`HalfCall::is_cancelled`].
//! - When the OS refuses that thread at the close, the half's `close` never runs, and the half's
//!   `Drop` is what ends its work.
//!
//! One lock guards the driver's state. No code of the half's runs under it and no call drops
//! under it; an answer or an event goes to the test under it, so none arrives after the `cancel`,
//! `unlisten` or `close` that ends it returned.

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

/// The names a host gives its threads (`framebind-host`'s `plugin_halves`).
const CALL_THREAD: &str = "framebind-plugin";
const CONTROL_THREAD: &str = "framebind-plugin-control";

/// What a half answered a call.
type Answer = Result<Vec<u8>, PluginError>;

/// Runs one [`PlatformHalf`] as a host does (see the module docs). Dropped, it closes the half, if
/// the test did not, and waits for no thread, so a panic in that `close` fails no test: a test of
/// the close calls [`close`](HalfDriver::close), then
/// [`wait_for_hooks`](HalfDriver::wait_for_hooks). `Debug` shows counts only.
pub struct HalfDriver {
    shared: Arc<Shared>,
}

impl HalfDriver {
    /// A driver of `half`, with its threads started. The test keeps a clone of the `Arc` to
    /// reach the half's fakes.
    ///
    /// # Panics
    ///
    /// When the half's `concurrency` is outside 1 to [`MAX_HALF_THREADS`], which a host refuses,
    /// or when the OS refuses a thread.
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
        // Made first, so a refused thread start still ends the threads before it.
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

    /// Queues a call of `method` with `payload`, marked as the channel's flag says. The ticket
    /// waits for its answer.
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
            // The ticket holds the receiver, so the send reaches it.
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

    /// Cancels `ticket`'s call: one that waits for a thread never reaches the half, one the half
    /// has gets the half's `cancel`, and one that was answered is left alone: its answer
    /// stays in the ticket, where a host's bridge would drop it. No answer comes after this
    /// returned.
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

    /// The first listener arrived: queues the half's `listen`, and records its events from now
    /// on. After the close it records nothing.
    ///
    /// # Panics
    ///
    /// When the driver listens already: a host runs `listen` once until the last listener left.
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

    /// The last listener left: queues the half's `unlisten`; events from now on are dropped.
    /// After the close it does nothing.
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

    /// The host closed: every pending call ends [`PluginError::HostGone`]; then the half gets
    /// `cancel` for each call it has, `unrun` for each that no thread took, and `close`, once. A
    /// driver that listens sends no `unlisten` first, as a host sends none.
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

    /// Waits until every call left the queue and the half's `call` returned for each. A reply
    /// the half kept can still come after it.
    ///
    /// # Panics
    ///
    /// After 10 s, a hang guard.
    pub fn wait_for_calls(&self) {
        drop(self.shared.wait_while(
            |state| !state.queue.is_empty() || state.running > 0,
            "a call did not return",
        ));
    }

    /// Waits until every `cancel`, `listen`, `unlisten`, `unrun` and `close` asked for has
    /// returned.
    ///
    /// # Panics
    ///
    /// When one of them panicked since the last wait, naming it, and after 10 s, a hang guard.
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

/// One call given to the half, and the end its answer arrives at.
#[derive(Debug)]
pub struct CallTicket {
    id: u64,
    answers: Receiver<Answer>,
}

impl CallTicket {
    /// The call's id, which the half's `cancel` names.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Waits for the call's answer. On a sensitive channel the test wipes the bytes it gets, if
    /// it counts blocks freed unwiped.
    ///
    /// # Panics
    ///
    /// When the call was cancelled, when its answer was taken already, and after 10 s, a hang
    /// guard.
    pub fn answer(&self) -> Result<Vec<u8>, PluginError> {
        match self.answers.recv_timeout(CALL_TIMEOUT) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => panic!("the half did not answer the call"),
            Err(RecvTimeoutError::Disconnected) => {
                panic!("the call was cancelled, or its answer was taken: it has no answer")
            }
        }
    }

    /// The call's answer if it came and was not taken, with no wait: `None` for a cancelled call.
    pub fn try_answer(&self) -> Option<Result<Vec<u8>, PluginError>> {
        self.answers.try_recv().ok()
    }
}

/// The events the half sent since one [`HalfDriver::listen`], in the order they came, until the
/// driver's `unlisten` or close.
#[derive(Debug)]
pub struct EventLog {
    events: Receiver<SentEvent>,
}

impl EventLog {
    /// Waits for the next event and takes it out of the log.
    ///
    /// # Panics
    ///
    /// When the driver stopped listening with no event left, and after 10 s, a hang guard.
    pub fn wait_next(&self) -> SentEvent {
        self.events
            .recv_timeout(CALL_TIMEOUT)
            .expect("the half sends an event")
    }

    /// Takes out every event that came so far, with no wait.
    pub fn take(&self) -> Vec<SentEvent> {
        self.events.try_iter().collect()
    }
}

/// One event a half sent. `Debug` shows the payload's length, never its bytes.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SentEvent {
    /// The event number, as the plugin defines it.
    pub event: u32,
    /// The encoded payload.
    pub payload: Vec<u8>,
}

impl SentEvent {
    /// The event `event` with `payload`, for a test to compare with.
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
/// half that keeps a reply or its events' sender does not keep itself alive.
struct Shared {
    channel: Channel,
    state: Mutex<State>,
    /// Told of every change of `state`.
    changed: Condvar,
}

#[derive(Default)]
struct State {
    last_id: u64,
    /// The calls no thread took.
    queue: VecDeque<HalfCall>,
    /// The calls that have no answer, no cancel and no close.
    pending: HashMap<u64, Pending>,
    /// How many of the half's `call`s run now.
    running: usize,
    hooks: VecDeque<Hook>,
    /// The control thread runs a hook now.
    in_hook: bool,
    /// The first hook that panicked since the last wait.
    failed_hook: Option<&'static str>,
    /// Where events go while the driver listens.
    log: Option<Sender<SentEvent>>,
    closed: bool,
}

struct Pending {
    cancelled: Arc<AtomicBool>,
    /// A thread took the call out of the queue: the half has it.
    is_taken: bool,
    answer_to: Sender<Answer>,
}

/// A hook of the half's for the control thread.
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
    /// A poisoned lock is taken over: no code of the half's runs under it, so its state is whole.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits while `busy`, at most the hang guard, then fails with `hung`.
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

    /// A call thread's life: the queue's calls in order, until the close.
    fn run_calls(&self, half: &dyn PlatformHalf) {
        while let Some(call) = self.next_call() {
            // A panic drops the call as it unwinds, and its reply answers `HALF_FAILED_CODE`.
            if let Err(panic) = catch_unwind(AssertUnwindSafe(|| half.call(call))) {
                drop_panic_payload(panic);
            }
            self.lock().running -= 1;
            self.changed.notify_all();
        }
    }

    /// The next call, now the half's; `None` once the driver closed.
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

    /// The control thread's life: the hooks in order, until the close's last one.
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

    /// The next hook; `None` once the driver closed and every hook ran.
    fn next_hook(&self) -> Option<Hook> {
        let mut state = self
            .changed
            .wait_while(self.lock(), |state| state.hooks.is_empty() && !state.closed)
            .unwrap_or_else(PoisonError::into_inner);
        let hook = state.hooks.pop_front()?;
        state.in_hook = true;
        Some(hook)
    }

    /// The half's answer to call `id`: to its ticket, or wiped when the call was cancelled, the
    /// driver closed or the ticket is gone.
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

    /// An event of the half's: to the log while the driver listens, or wiped.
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

/// Starts a detached thread: it ends once the driver closed.
fn start_thread(name: &str, body: impl FnOnce() + Send + 'static) {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(body)
        .expect("the OS starts a test's thread");
}

/// Wipes bytes that reach nobody, whatever the channel's flag, as a host does: core wipes a
/// sensitive call's payload when the call drops, and a cancelled call's reply answers nothing.
fn wipe(bytes: Vec<u8>) {
    let cancelled = Arc::new(AtomicBool::new(true));
    let reply = HalfReply::new(0, true, cancelled, Arc::new(|_, _| {}));
    drop(HalfCall::new(0, 0, true, bytes, reply));
}
