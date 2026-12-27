//! One call's state, shared by the call's pool thread and the session's delegate: where the
//! call is (started, receiving, done), the reason the half recorded for ending it, the task's
//! handle and the reply being built. The session calls its entry points from its delegate
//! queue; the pool thread waits on it until the task ends.
//!
//! One `Mutex` guards the state and one `Condvar` wakes the pool thread at the end. No code of
//! the session runs under the lock: the session's header lookup runs before it is taken, and
//! the engine calls the session's `cancel` after it is let go.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use framebind_plugin_https::platform::ReplyWriter;
use framebind_text::unwind::drop_panic_payload;
use zeroize::Zeroizing;

use super::TaskHandle;

/// Why the half ended a task itself, recorded before it cancels the task; the first reason
/// recorded stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    /// Rust cancelled the call (`PlatformHalf::cancel`): the call answers nothing.
    CancelledByRust,
    /// The host closed (`PlatformHalf::close`): the call answers nothing.
    Closed,
    /// The body passed the request's cap: code 5.
    TooLarge,
    /// A status outside 100 to 599, or a kept value refused: code 4.
    BadResponse,
    /// An entry point panicked, or the session's events came out of order: code 4.
    Failed,
}

/// How a task ended, as the session's completion reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TaskEnd {
    /// With no error.
    Finished,
    /// With an error of the URL system's domain (`NSURLErrorDomain`): its code.
    UrlError(i64),
    /// With an error of any other domain.
    OtherError,
}

/// The session's answer to a response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Disposition {
    /// Go on and deliver the body.
    Allow,
    /// Cancel the task (`NSURLSessionResponseCancel`): its end comes with the cancel code.
    Cancel,
}

/// The session's next step after a body chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    /// Deliver the next chunk.
    Continue,
    /// Cancel the task: its end comes with the cancel code.
    Cancel,
}

/// One call's state; see the module docs.
pub(crate) struct CallEvents {
    /// The response headers the reply keeps, in the request's order.
    kept: Vec<String>,
    /// The body cap, as the wire carries it.
    cap: u32,
    state: Mutex<CallState>,
    ended: Condvar,
    /// Wakes a test that waits for the handle ([`CallEvents::wait_handle`]).
    #[cfg(test)]
    known: Condvar,
}

struct CallState {
    phase: Phase,
    reason: Option<Reason>,
    handle: Option<TaskHandle>,
}

/// Where a call is.
enum Phase {
    /// The task is made; no response has come.
    Started,
    /// The response came: the reply is being built.
    Receiving(ReplyWriter),
    /// An authentication challenge came and its failure response is the reply, with an empty
    /// body: the session cancelled the challenge so the request is not sent again, and the
    /// task's cancel code answers this reply.
    Answered(ReplyWriter),
    /// The task ended; the reply, if a response came and no reason dropped it, until the pool
    /// thread takes it, and whether it is a challenge's answer.
    Done(TaskEnd, Option<ReplyWriter>, bool),
}

/// What the pool thread finds when the task ended.
pub(crate) struct Ended {
    pub(crate) end: TaskEnd,
    pub(crate) reason: Option<Reason>,
    pub(crate) writer: Option<ReplyWriter>,
    /// Whether the reply is a challenge's answer ([`CallEvents::challenged`]).
    pub(crate) answered: bool,
}

impl CallEvents {
    /// The state of a call that keeps `kept` and whose body cap is `cap`.
    pub(crate) fn new(kept: Vec<String>, cap: u32) -> CallEvents {
        CallEvents {
            kept,
            cap,
            state: Mutex::new(CallState {
                phase: Phase::Started,
                reason: None,
                handle: None,
            }),
            ended: Condvar::new(),
            #[cfg(test)]
            known: Condvar::new(),
        }
    }

    /// Delegate queue: the response came, with `status`, the length it names (negative for
    /// none) and `header`, which reads one response header by name as the platform gives it
    /// (repeated fields joined). Makes the reply, or records the reason that refuses it. A
    /// panic here, the lookup's included, records `Failed`.
    pub(crate) fn response(
        &self,
        status: i64,
        expected_len: i64,
        header: &mut dyn FnMut(&str) -> Option<Zeroizing<String>>,
    ) -> Disposition {
        let made = catch_unwind(AssertUnwindSafe(|| {
            self.make_reply(status, expected_len, header, Phase::Receiving)
        }));
        self.caught(made).unwrap_or(Disposition::Cancel)
    }

    /// Delegate queue: an authentication challenge came (a 401, or a proxy's 407), whose failure
    /// response has `status` and `header`, as [`response`](Self::response) reads them. Makes
    /// the reply with an empty body, which the task's cancel code then answers, or records the
    /// reason that refuses it; the session cancels the challenge either way, so the request is
    /// never sent a second time. A panic here records `Failed`.
    pub(crate) fn challenged(
        &self,
        status: i64,
        header: &mut dyn FnMut(&str) -> Option<Zeroizing<String>>,
    ) {
        // The body is empty by contract: the challenge is cancelled before any body comes.
        let made = catch_unwind(AssertUnwindSafe(|| {
            self.make_reply(status, 0, header, Phase::Answered)
        }));
        self.caught(made);
    }

    /// The reply for a response, stored as `held` makes it (the body to follow, or a
    /// challenge's answer); `Cancel` once a reason is recorded, when the response is refused
    /// (`BadResponse`) and for a second response (`Failed`).
    fn make_reply(
        &self,
        status: i64,
        expected_len: i64,
        header: &mut dyn FnMut(&str) -> Option<Zeroizing<String>>,
        held: fn(ReplyWriter) -> Phase,
    ) -> Disposition {
        if self.is_ending() {
            return Disposition::Cancel;
        }
        // The session's lookup runs before the lock is taken.
        let values: Vec<Option<Zeroizing<String>>> =
            self.kept.iter().map(|name| header(name)).collect();
        let kept: Vec<Option<&str>> = values
            .iter()
            .map(|value| value.as_ref().map(|value| value.as_str()))
            .collect();
        // A negative length names none; the writer holds the hint to the cap.
        let hint = usize::try_from(expected_len.max(0)).unwrap_or(usize::MAX);
        let Ok(writer) = ReplyWriter::new(status, &kept, hint, self.cap) else {
            self.record(Reason::BadResponse);
            return Disposition::Cancel;
        };
        let mut state = lock(&self.state);
        if state.reason.is_none() && matches!(state.phase, Phase::Started) {
            state.phase = held(writer);
            return Disposition::Allow;
        }
        state.reason.get_or_insert(Reason::Failed);
        drop(state);
        drop(writer);
        Disposition::Cancel
    }

    /// Delegate queue: one range of the body, as the platform hands it over (after it undid any
    /// content encoding). Past the cap the reply is wiped and `TooLarge` recorded; a chunk
    /// before any response, or after a challenge's answer, records `Failed`.
    pub(crate) fn body(&self, chunk: &[u8]) -> Flow {
        let pushed = catch_unwind(AssertUnwindSafe(|| self.push(chunk)));
        self.caught(pushed).unwrap_or(Flow::Cancel)
    }

    /// Appends `chunk` to the reply; `Cancel` once a reason is recorded.
    fn push(&self, chunk: &[u8]) -> Flow {
        #[cfg(test)]
        super::fault::panic_if_asked(super::fault::EntryPoint::Body);
        let mut state = lock(&self.state);
        if state.reason.is_some() {
            return Flow::Cancel;
        }
        let Phase::Receiving(writer) = &mut state.phase else {
            state.reason = Some(Reason::Failed);
            return Flow::Cancel;
        };
        // The writer only takes memory for its next piece, and frees none: no code of another
        // party runs under the lock.
        if writer.push_body(chunk).is_ok() {
            return Flow::Continue;
        }
        let refused = std::mem::replace(&mut state.phase, Phase::Started);
        state.reason = Some(Reason::TooLarge);
        drop(state);
        drop(refused);
        Flow::Cancel
    }

    /// Delegate queue: the task ended, once; a later call does nothing. Wakes the pool thread.
    pub(crate) fn complete(&self, end: TaskEnd) {
        let ended = catch_unwind(AssertUnwindSafe(|| self.set_done(end)));
        if self.caught(ended).is_none() {
            // The pool thread waits for an end: give it one; `Failed` answers 4.
            self.set_done(end);
        }
    }

    /// Marks the task ended with `end`, keeping the reply for the pool thread, and wakes it.
    fn set_done(&self, end: TaskEnd) {
        #[cfg(test)]
        super::fault::panic_if_asked(super::fault::EntryPoint::Complete);
        let mut state = lock(&self.state);
        if matches!(state.phase, Phase::Done(..)) {
            return;
        }
        let (writer, answered) = match std::mem::replace(&mut state.phase, Phase::Started) {
            Phase::Receiving(writer) => (Some(writer), false),
            Phase::Answered(writer) => (Some(writer), true),
            Phase::Started | Phase::Done(..) => (None, false),
        };
        state.phase = Phase::Done(end, writer, answered);
        drop(state);
        self.ended.notify_all();
    }

    /// The value of a caught call, or `None` after a panic, whose payload is dropped here and
    /// which records `Failed`.
    fn caught<T>(&self, result: std::thread::Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(payload) => {
                drop_panic_payload(payload);
                self.record(Reason::Failed);
                None
            }
        }
    }

    /// Whether a reason is recorded or the task ended.
    fn is_ending(&self) -> bool {
        let state = lock(&self.state);
        state.reason.is_some() || matches!(state.phase, Phase::Done(..))
    }

    /// Records `reason` unless one is recorded.
    fn record(&self, reason: Reason) {
        lock(&self.state).reason.get_or_insert(reason);
    }

    /// Pool thread: the session made the task `handle`. True when a reason was recorded before
    /// the handle was known and the task has not ended, so the engine cancels it now.
    pub(super) fn started(&self, handle: TaskHandle) -> bool {
        let mut state = lock(&self.state);
        state.handle = Some(handle);
        #[cfg(test)]
        self.known.notify_all();
        state.reason.is_some() && !matches!(state.phase, Phase::Done(..))
    }

    /// Waits until the pool thread stored the task's handle, for at most `limit`; false when it
    /// did not. A reason recorded before that is cancelled by the pool thread
    /// ([`started`](Self::started)), one recorded after it by the thread that records it.
    #[cfg(test)]
    pub(crate) fn wait_handle(&self, limit: std::time::Duration) -> bool {
        let state = lock(&self.state);
        let (state, _) = self
            .known
            .wait_timeout_while(state, limit, |state| state.handle.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        state.handle.is_some()
    }

    /// Records `reason` unless one is recorded; the task's handle to cancel, when the task is
    /// made and has not ended. Before the handle is known, the pool thread cancels the task
    /// once it stores it ([`started`](Self::started)).
    pub(super) fn end_with(&self, reason: Reason) -> Option<TaskHandle> {
        let mut state = lock(&self.state);
        state.reason.get_or_insert(reason);
        if matches!(state.phase, Phase::Done(..)) {
            return None;
        }
        state.handle
    }

    /// Pool thread: waits until the task ended; how, the reason, and the reply when one is
    /// left.
    pub(super) fn wait(&self) -> Ended {
        let mut state = lock(&self.state);
        loop {
            let reason = state.reason;
            if let Phase::Done(end, writer, answered) = &mut state.phase {
                return Ended {
                    end: *end,
                    reason,
                    writer: writer.take(),
                    answered: *answered,
                };
            }
            state = self
                .ended
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Locks a call's state. A poisoned lock is recovered: no code of the session or of the app
/// runs under it, and each change under it is one assignment.
fn lock(mutex: &Mutex<CallState>) -> MutexGuard<'_, CallState> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The kept count, the cap and where the call is; never a header or a byte of the reply.
impl fmt::Debug for CallEvents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallEvents")
            .field("kept", &self.kept.len())
            .field("cap", &self.cap)
            .finish_non_exhaustive()
    }
}
