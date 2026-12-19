//! The half's engine, all safe Rust, on every target: it takes a call off the channel, reads
//! and checks the request before any connection, hands it to a [`Session`], waits for the task
//! to end and answers the call once.
//!
//! A call blocks its pool thread until its task ends, so the host's pool, at most the half's
//! concurrency threads, bounds the tasks in flight, and a call queued in the pool waits toward
//! its deadline as on Android. A cancel ([`Engine::cancel`]) and the close ([`Engine::close`])
//! run on the host's control thread: each records its reason on the call before it cancels the
//! task, so the task's end, which comes with the cancel code, answers as the reason says.
//!
//! Locks: the session slot's lock, the table's lock and each call's lock are never held
//! together, and no session code runs under any of them, but for the one open of the session
//! under the slot's lock (see [`Engine::session`]).

mod answer;
mod events;
/// A test's seam: makes the next `body` or `complete` on the thread that asked panic inside its
/// catch, once, as a delegate method that panics. Production never reads it.
#[cfg(test)]
pub(crate) mod fault;
mod task;

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::{HalfCall, PluginError};
use framebind_plugin_https::platform::{AllowedHosts, ErrorCode, SEND};

pub(crate) use answer::{Verdict, verdict};
use events::Ended;
pub(crate) use events::{CallEvents, Reason};
// The session's and the tests' names: off Apple systems only the tests use them.
#[cfg(any(test, target_vendor = "apple"))]
pub(crate) use events::{Disposition, Flow, TaskEnd};
#[cfg(any(test, target_vendor = "apple"))]
pub(crate) use task::RequestBody;
pub(crate) use task::TaskSpec;
#[cfg(all(test, target_vendor = "apple"))]
pub(crate) use task::accept;

/// The seam between the engine and the platform's URL system: one session per half, opened at
/// the first call that passes its checks and closed once, at the host's close.
///
/// `start` runs on a pool thread, `cancel` on the pool thread or the host's control thread, and
/// `close` on the control thread; each returns promptly. A started task's events reach its
/// [`CallEvents`] from the session's own delegate queue, one at a time and in order: the
/// response, the body's chunks, then exactly one end ([`CallEvents::complete`]), which a
/// cancel or the close also leads to.
pub(crate) trait Session: Send + Sync {
    /// Makes and starts the task of `task`, whose events go to `events`; its handle.
    ///
    /// # Errors
    ///
    /// [`StartError::UrlMismatch`] when the platform's parse of the URL reads back another
    /// scheme, host, port or path, and [`StartError::Failed`] when no task could be made (the
    /// session was closed, among others). No task exists then and `task` is dropped.
    fn start(&self, task: TaskSpec, events: Arc<CallEvents>) -> Result<TaskHandle, StartError>;

    /// Cancels the task `task`, if it has not ended: its end comes with the cancel code.
    fn cancel(&self, task: &TaskHandle);

    /// Cancels every task and lets go of the session.
    fn close(&self);
}

/// Opens the half's session, given the half's concurrency: the most connections per host.
///
/// # Errors
///
/// [`StartError::PlatformStores`] when the session's cookie store, cache or credential store,
/// read back, is not nil, and [`StartError::Failed`] when no session could be made.
pub(crate) type SessionOpener =
    Box<dyn Fn(usize) -> Result<Arc<dyn Session>, StartError> + Send + Sync>;

/// A task of the session, by the number the session gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TaskHandle(pub(crate) u64);

/// Why a session made no task, or could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartError {
    /// The platform's parse of the URL reads back differently: code 6.
    UrlMismatch,
    /// The session's cookie store, cache or credential store is not nil: code 7.
    PlatformStores,
    /// No session or task could be made: code 4.
    Failed,
}

impl StartError {
    /// The code the call answers.
    fn error_code(self) -> ErrorCode {
        match self {
            StartError::UrlMismatch => ErrorCode::Refused,
            StartError::PlatformStores => ErrorCode::PlatformStores,
            StartError::Failed => ErrorCode::Io,
        }
    }
}

/// The half's session, from the first call that needs one to the close.
enum Slot {
    Unopened,
    Open(Arc<dyn Session>),
    Closed,
}

/// The half's engine: the session and the calls whose task may run.
pub(crate) struct Engine {
    open: SessionOpener,
    concurrency: usize,
    slot: Mutex<Slot>,
    /// Each running call's state, by call id: an entry lives while its `call` runs, so the
    /// host's pool, at most the half's concurrency threads, bounds the table.
    calls: Mutex<HashMap<u64, Arc<CallEvents>>>,
}

impl Engine {
    /// An engine with no session, which opens one with `open` at the first call that needs
    /// it, given `concurrency`.
    pub(crate) fn new(open: SessionOpener, concurrency: usize) -> Engine {
        Engine {
            open,
            concurrency,
            slot: Mutex::new(Slot::Unopened),
            calls: Mutex::new(HashMap::new()),
        }
    }

    /// Pool thread: runs `call` against `hosts` (`None`: no allowed host, every call refused)
    /// until its task ends, and answers it once. The request is read and checked before the
    /// session is opened, and the call's cancel flag is read after its state is registered,
    /// so a cancel that came before reaches it either way.
    pub(crate) fn call(&self, hosts: Option<&AllowedHosts>, mut call: HalfCall) {
        if call.method() != SEND {
            return call.reply(Err(PluginError::UnknownMethod));
        }
        let accepted = match task::accept(call.take_payload(), hosts) {
            Ok(accepted) => accepted,
            Err(code) => return answer(call, code),
        };
        let events = Arc::new(CallEvents::new(accepted.kept, accepted.cap));
        let _entry = Entry::register(&self.calls, call.id(), &events);
        // A call cancelled already opens no session; the read after the open stays, for a
        // cancel that comes during it.
        if call.is_cancelled() {
            return;
        }
        let session = match self.session() {
            Ok(session) => session,
            Err(code) => return answer(call, code),
        };
        if call.is_cancelled() {
            return;
        }
        let handle = match session.start(accepted.task, Arc::clone(&events)) {
            Ok(handle) => handle,
            Err(error) => return answer(call, error.error_code()),
        };
        if events.started(handle) {
            session.cancel(&handle);
        }
        drop(session);
        finish(call, events.wait());
    }

    /// The open session, opened here at the first call that needs it; the code to answer when
    /// it cannot be opened (the next call tries again), or `Io` once the host closed.
    ///
    /// The open runs under the slot's lock, so a half opens one session however many calls
    /// arrive at once. It is this crate's own session code, which calls no code of the app.
    fn session(&self) -> Result<Arc<dyn Session>, ErrorCode> {
        let mut slot = lock(&self.slot);
        match &*slot {
            Slot::Open(session) => Ok(Arc::clone(session)),
            Slot::Closed => Err(ErrorCode::Io),
            Slot::Unopened => {
                let session = (self.open)(self.concurrency).map_err(StartError::error_code)?;
                *slot = Slot::Open(Arc::clone(&session));
                Ok(session)
            }
        }
    }

    /// Control thread: Rust cancelled call `id`. Its task is cancelled, and the call answers
    /// nothing. A call whose task is not made starts none: the host set its flag before this ran.
    pub(crate) fn cancel(&self, id: u64) {
        let Some(events) = lock(&self.calls).get(&id).map(Arc::clone) else {
            return;
        };
        let Some(handle) = events.end_with(Reason::CancelledByRust) else {
            return;
        };
        // Not under the slot's lock: the session's cancel may end the task at once.
        let session = match &*lock(&self.slot) {
            Slot::Open(session) => Some(Arc::clone(session)),
            Slot::Unopened | Slot::Closed => None,
        };
        if let Some(session) = session {
            session.cancel(&handle);
        }
    }

    /// Control thread, once: the host closed. Every running call's task ends with `Closed`, the
    /// session is closed and let go, and a later call starts nothing.
    pub(crate) fn close(&self) {
        let old = std::mem::replace(&mut *lock(&self.slot), Slot::Closed);
        let running: Vec<Arc<CallEvents>> = lock(&self.calls).values().map(Arc::clone).collect();
        for events in running {
            // The session's close cancels every task, these among them.
            let _ = events.end_with(Reason::Closed);
        }
        if let Slot::Open(session) = old {
            session.close();
        }
    }
}

/// A call's entry in the table, removed when it drops, on unwind too.
struct Entry<'a> {
    calls: &'a Mutex<HashMap<u64, Arc<CallEvents>>>,
    id: u64,
}

impl<'a> Entry<'a> {
    fn register(
        calls: &'a Mutex<HashMap<u64, Arc<CallEvents>>>,
        id: u64,
        events: &Arc<CallEvents>,
    ) -> Entry<'a> {
        lock(calls).insert(id, Arc::clone(events));
        Entry { calls, id }
    }
}

impl Drop for Entry<'_> {
    fn drop(&mut self) {
        let removed = lock(self.calls).remove(&self.id);
        drop(removed);
    }
}

/// Answers `call` once its task ended: the reply, the error code, or nothing for a call Rust
/// cancelled or the host closed. Every path hands the reply to the call or drops it, which
/// wipes it.
fn finish(call: HalfCall, ended: Ended) {
    let Ended {
        end,
        reason,
        writer,
        answered,
    } = ended;
    match verdict(end, reason, answered) {
        _ if call.is_cancelled() => drop(writer),
        Verdict::Reply => match writer {
            Some(writer) => call.reply(Ok(writer.finish())),
            // A task that ended well with no response: the platform broke its order.
            None => answer(call, ErrorCode::Io),
        },
        Verdict::Error(code) => {
            drop(writer);
            answer(call, code);
        }
        // The host closed but the call's flag is not set: the bridge drops the answer.
        Verdict::Nothing => {
            drop(writer);
            answer(call, ErrorCode::Io);
        }
    }
}

/// Answers `call` with `code` and its fixed message.
fn answer(call: HalfCall, code: ErrorCode) {
    call.reply(Err(PluginError::Plugin {
        code: code.code(),
        message: code.message().to_owned(),
    }));
}

/// Locks one of the engine's mutexes. A poisoned lock is recovered: no code of the session or
/// of the app runs under any of them, so a panic there left nothing half-changed but the
/// session's open, whose slot stays `Unopened`.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The concurrency and the running count; never a request.
impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engine")
            .field("concurrency", &self.concurrency)
            .field("running", &lock(&self.calls).len())
            .finish_non_exhaustive()
    }
}
