//! One call's state, shared by the call's pool thread and the session's delegate. The session
//! reports events from its delegate queue, and the pool thread waits until the task ends.
//!
//! No code of the session runs under the lock: the header lookup runs before it is taken, and the
//! engine calls the session's `cancel` after it is released.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use framebind_plugin_https::platform::ReplyWriter;
use framebind_text::unwind::drop_panic_payload;
use zeroize::Zeroizing;

use super::TaskHandle;

/// Why the half ended a task itself, recorded before it cancels the task. The first reason stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    /// The call answers nothing.
    CancelledByRust,
    /// The call answers nothing.
    Closed,
    /// The body passed the request's cap: `ErrorCode::TooLarge`.
    TooLarge,
    /// A status outside 100 to 599, or a kept value refused: `ErrorCode::Io`.
    BadResponse,
    /// An entry point panicked, or the session's events came out of order: `ErrorCode::Io`.
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TaskEnd {
    Finished,
    UrlError(i64),
    OtherError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Disposition {
    Allow,
    /// Cancel the task. Its end comes with the cancel code.
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    Continue,
    /// Cancel the task. Its end comes with the cancel code.
    Cancel,
}

pub(crate) struct CallEvents {
    kept: Vec<String>,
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

enum Phase {
    Started,
    Receiving(ReplyWriter),
    /// An authentication challenge came, and its failure response with an empty body is the reply.
    /// The session cancelled the challenge, so the task ends with the cancel code.
    Answered(ReplyWriter),
    /// The task ended. Holds the reply until the pool thread takes it, and whether it is a
    /// challenge's answer.
    Done(TaskEnd, Option<ReplyWriter>, bool),
}

pub(crate) struct Ended {
    pub(crate) end: TaskEnd,
    pub(crate) reason: Option<Reason>,
    pub(crate) writer: Option<ReplyWriter>,
    pub(crate) answered: bool,
}

impl CallEvents {
    /// `kept` are the response headers to keep, and `cap` is the body cap.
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

    /// Called on the delegate queue when the response came. A negative `expected_len` means that no
    /// length was named. `header` reads one response header by name, with repeated fields joined.
    /// Makes the reply, or records the reason that refuses it.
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

    /// Called on the delegate queue for an authentication challenge (a 401, or a proxy's 407) with
    /// its failure response. Makes a reply with an empty body, or records the reason that refuses
    /// it. The session cancels the challenge either way, so the request is never sent a second
    /// time.
    pub(crate) fn challenged(
        &self,
        status: i64,
        header: &mut dyn FnMut(&str) -> Option<Zeroizing<String>>,
    ) {
        // No body comes, as the challenge is cancelled first.
        let made = catch_unwind(AssertUnwindSafe(|| {
            self.make_reply(status, 0, header, Phase::Answered)
        }));
        self.caught(made);
    }

    /// Stores the reply for a response in the phase that `held` makes. `Cancel` when a reason is
    /// recorded already, when the response is refused (`BadResponse`) and for a second response
    /// (`Failed`).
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
        // A negative length names none. The writer holds the hint to the cap.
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

    /// Called on the delegate queue with one range of the body, after the platform undid any
    /// content encoding. Past the cap the reply is wiped and `TooLarge` recorded. A chunk before
    /// any response, or after a challenge's answer, records `Failed`.
    pub(crate) fn body(&self, chunk: &[u8]) -> Flow {
        let pushed = catch_unwind(AssertUnwindSafe(|| self.push(chunk)));
        self.caught(pushed).unwrap_or(Flow::Cancel)
    }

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
        // The writer only allocates here and frees nothing, so no foreign code runs under the lock.
        if writer.push_body(chunk).is_ok() {
            return Flow::Continue;
        }
        let refused = std::mem::replace(&mut state.phase, Phase::Started);
        state.reason = Some(Reason::TooLarge);
        drop(state);
        drop(refused);
        Flow::Cancel
    }

    /// Called on the delegate queue when the task ended. Wakes the pool thread. A second call does
    /// nothing.
    pub(crate) fn complete(&self, end: TaskEnd) {
        let ended = catch_unwind(AssertUnwindSafe(|| self.set_done(end)));
        if self.caught(ended).is_none() {
            // The pool thread waits for an end, so give it one. `Failed` decides the answer.
            self.set_done(end);
        }
    }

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

    /// `None` after a panic, which records `Failed`.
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

    fn is_ending(&self) -> bool {
        let state = lock(&self.state);
        state.reason.is_some() || matches!(state.phase, Phase::Done(..))
    }

    fn record(&self, reason: Reason) {
        lock(&self.state).reason.get_or_insert(reason);
    }

    /// Stores the handle of the task the session made. True when a reason was recorded before and
    /// the task has not ended, so the engine has to cancel it now.
    pub(super) fn started(&self, handle: TaskHandle) -> bool {
        let mut state = lock(&self.state);
        state.handle = Some(handle);
        #[cfg(test)]
        self.known.notify_all();
        state.reason.is_some() && !matches!(state.phase, Phase::Done(..))
    }

    /// Waits until the pool thread stored the task's handle, for at most `limit`. False when it did
    /// not.
    #[cfg(test)]
    pub(crate) fn wait_handle(&self, limit: std::time::Duration) -> bool {
        let state = lock(&self.state);
        let (state, _) = self
            .known
            .wait_timeout_while(state, limit, |state| state.handle.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        state.handle.is_some()
    }

    /// Records `reason` unless one is recorded, and returns the handle of a task to cancel. Before
    /// the handle is known this returns `None`, and the pool thread cancels the task in
    /// [`started`](Self::started).
    pub(super) fn end_with(&self, reason: Reason) -> Option<TaskHandle> {
        let mut state = lock(&self.state);
        state.reason.get_or_insert(reason);
        if matches!(state.phase, Phase::Done(..)) {
            return None;
        }
        state.handle
    }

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

/// A poisoned lock is taken over: no code of the session or the app runs under it, and each change
/// under it is one assignment.
fn lock(mutex: &Mutex<CallState>) -> MutexGuard<'_, CallState> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Never shows a header or a byte of the reply.
impl fmt::Debug for CallEvents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallEvents")
            .field("kept", &self.kept.len())
            .field("cap", &self.cap)
            .finish_non_exhaustive()
    }
}
