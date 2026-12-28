//! The half's engine. It checks a request before any connection, hands it to a [`Session`], waits
//! for the task to end and answers the call once.
//!
//! A call blocks its pool thread until its task ends, so the host's pool bounds the tasks in
//! flight. A call queued in the pool waits toward its deadline. A cancel and the close run on the
//! host's control thread. Each records its reason on the call before it cancels the task, so that
//! the task's end is answered as the reason says.
//!
//! The locks of the session slot, the table of calls and each call are never held together. No
//! session code runs under any of them, except the one open of the session under the slot's lock
//! (see [`Engine::session`]).

mod answer;
mod events;
/// Makes an entry point panic inside its catch, once.
#[cfg(test)]
pub(crate) mod fault;

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::{HalfCall, PluginError};
use framebind_plugin_https::platform::{
    AllowedHosts, ErrorCode, RunningCalls, SEND, TaskSpec, accept,
};

pub(crate) use answer::{Verdict, verdict};
use events::Ended;
pub(crate) use events::{CallEvents, Reason};
// Off Apple systems only the tests use these.
#[cfg(any(test, target_vendor = "apple"))]
pub(crate) use events::{Disposition, Flow, TaskEnd};

/// The platform's URL system. A half opens one session at the first call that passes its checks,
/// and closes it once, at the host's close.
///
/// Every method must return promptly. `start` runs on a pool thread, `cancel` on a pool thread or
/// the host's control thread, and `close` on the control thread. A started task's events reach its
/// [`CallEvents`] from the session's delegate queue, one at a time and in order: the response, the
/// body's chunks, then exactly one end ([`CallEvents::complete`]), also after a cancel or the
/// close.
pub(crate) trait Session: Send + Sync {
    /// Makes and starts a task whose events go to `events`.
    ///
    /// # Errors
    ///
    /// [`StartError::UrlMismatch`] when the platform's parse of the URL reads back another scheme,
    /// host, port or path, and [`StartError::Failed`] when no task could be made, for example after
    /// the close. No task exists then.
    fn start(&self, task: TaskSpec, events: Arc<CallEvents>) -> Result<TaskHandle, StartError>;

    /// Cancels the task, if it has not ended. Its end comes with the cancel code.
    fn cancel(&self, task: &TaskHandle);

    fn close(&self);

    /// Tells a test that the engine stored the handle, so that a cancel from now on finds it.
    #[cfg(test)]
    fn handle_kept(&self, _task: &TaskHandle) {}
}

/// Opens the half's session with the most connections per host.
///
/// # Errors
///
/// [`StartError::PlatformStores`] when the session's cookie store, cache or credential store is not
/// nil, and [`StartError::Failed`] when no session could be made.
pub(crate) type SessionOpener =
    Box<dyn Fn(usize) -> Result<Arc<dyn Session>, StartError> + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TaskHandle(pub(crate) u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartError {
    /// The platform's parse of the URL reads back differently.
    UrlMismatch,
    /// The session's cookie store, cache or credential store is not nil.
    PlatformStores,
    /// No session or task could be made.
    Failed,
}

impl StartError {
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

pub(crate) struct Engine {
    /// `None` where the platform has no session: every call is answered `Missing`.
    open: Option<SessionOpener>,
    concurrency: usize,
    slot: Mutex<Slot>,
    calls: RunningCalls<CallEvents>,
}

impl Engine {
    /// Opens a session with `open` at the first call that needs it, given `concurrency`.
    pub(crate) fn new(open: Option<SessionOpener>, concurrency: usize) -> Engine {
        Engine {
            open,
            concurrency,
            slot: Mutex::new(Slot::Unopened),
            calls: RunningCalls::new(),
        }
    }

    /// Runs `call` on its pool thread until its task ends, and answers it once. With no `hosts`
    /// every call is refused. The call's cancel flag is read after its state is registered, so a
    /// cancel that came before is not missed.
    pub(crate) fn call(&self, hosts: Option<&AllowedHosts>, mut call: HalfCall) {
        let Some(open) = &self.open else {
            return call.reply(Err(PluginError::Missing));
        };
        if call.method() != SEND {
            return call.reply(Err(PluginError::UnknownMethod));
        }
        let Some(hosts) = hosts else {
            return call.reply(Err(ErrorCode::Refused.into()));
        };
        let accepted = match accept(call.take_payload(), hosts) {
            Ok(accepted) => accepted,
            Err(code) => return call.reply(Err(code.into())),
        };
        let events = Arc::new(CallEvents::new(accepted.kept, accepted.cap));
        let Some(_entry) = self.calls.register(call.id(), &events) else {
            return call.reply(Err(ErrorCode::Io.into()));
        };
        // The flag is read again after the open, for a cancel that comes during it.
        if call.is_cancelled() {
            return;
        }
        let session = match self.session(open) {
            Ok(session) => session,
            Err(code) => return call.reply(Err(code.into())),
        };
        if call.is_cancelled() {
            return;
        }
        let handle = match session.start(accepted.task, Arc::clone(&events)) {
            Ok(handle) => handle,
            Err(error) => return call.reply(Err(error.error_code().into())),
        };
        if events.started(handle) {
            session.cancel(&handle);
        }
        #[cfg(test)]
        session.handle_kept(&handle);
        drop(session);
        finish(call, events.wait());
    }

    /// The open session, opened at the first call that needs it. When that fails the next call
    /// tries again. `Io` once the host closed.
    ///
    /// The open runs under the slot's lock, so a half opens one session however many calls arrive
    /// at once.
    fn session(&self, open: &SessionOpener) -> Result<Arc<dyn Session>, ErrorCode> {
        let mut slot = lock(&self.slot);
        match &*slot {
            Slot::Open(session) => Ok(Arc::clone(session)),
            Slot::Closed => Err(ErrorCode::Io),
            Slot::Unopened => {
                let session = open(self.concurrency).map_err(StartError::error_code)?;
                *slot = Slot::Open(Arc::clone(&session));
                Ok(session)
            }
        }
    }

    /// Runs on the control thread. A call whose task is not made yet starts none: the host set its
    /// flag before this ran.
    pub(crate) fn cancel(&self, id: u64) {
        let Some(events) = self.calls.get(id) else {
            return;
        };
        let Some(handle) = events.end_with(Reason::CancelledByRust) else {
            return;
        };
        // Not under the slot's lock, as the session's cancel may end the task at once.
        let session = match &*lock(&self.slot) {
            Slot::Open(session) => Some(Arc::clone(session)),
            Slot::Unopened | Slot::Closed => None,
        };
        if let Some(session) = session {
            session.cancel(&handle);
        }
    }

    /// Runs on the control thread, once. Every running call's task ends with `Closed`, and a later
    /// call starts nothing.
    pub(crate) fn close(&self) {
        let old = std::mem::replace(&mut *lock(&self.slot), Slot::Closed);
        for events in self.calls.close() {
            // The session's close cancels every task, these among them.
            let _ = events.end_with(Reason::Closed);
        }
        if let Slot::Open(session) = old {
            session.close();
        }
    }
}

/// Answers `call` once its task ended. Every path hands the reply to the call or drops it, which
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
            // The task ended well with no response: the platform broke its order.
            None => call.reply(Err(ErrorCode::Io.into())),
        },
        Verdict::Error(code) => {
            drop(writer);
            call.reply(Err(code.into()));
        }
        // The bridge drops this answer when the host closed.
        Verdict::Nothing => {
            drop(writer);
            call.reply(Err(ErrorCode::Io.into()));
        }
    }
}

/// A poisoned lock is taken over. Only the open of the session can panic under one, and it leaves
/// the slot `Unopened`.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engine")
            .field("concurrency", &self.concurrency)
            .field("running", &self.calls)
            .finish_non_exhaustive()
    }
}
