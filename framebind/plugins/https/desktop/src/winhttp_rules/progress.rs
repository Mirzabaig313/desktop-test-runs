//! One request's progress, shared by the pool thread that runs it and WinHTTP's threads that
//! report on it: which operation runs, how it ended, and the waits with their bounds.
//!
//! One operation runs at a time ([`Progress::start`]), and WinHTTP uses the request's buffer only
//! while one does. A report only changes this record and wakes the pool thread. The record has
//! one lock, held for no call of WinHTTP.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use framebind_plugin_https::platform::{ErrorCode, TaskSpec};

use super::codes::{INCORRECT_STATE, INTERNAL, UNANSWERED, code_of};

/// `WINHTTP_CALLBACK_STATUS_*` of `winhttp.h`.
pub(crate) mod status {
    pub(crate) const CONNECTING_TO_SERVER: u32 = 0x4;
    pub(crate) const SENDING_REQUEST: u32 = 0x10;
    pub(crate) const HEADERS_AVAILABLE: u32 = 0x2_0000;
    pub(crate) const READ_COMPLETE: u32 = 0x8_0000;
    pub(crate) const WRITE_COMPLETE: u32 = 0x10_0000;
    pub(crate) const REQUEST_ERROR: u32 = 0x20_0000;
    pub(crate) const SENDREQUEST_COMPLETE: u32 = 0x40_0000;
}

/// An operation WinHTTP ends with a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operation {
    /// The request's headers go out.
    Send,
    /// A piece of its body goes out.
    Write,
    /// The response's headers come in.
    Receive,
    /// A piece of its body comes in.
    Read,
}

/// A report of WinHTTP's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Report {
    /// The connection is there, its TLS handshake done, and a request starts to go out on it. A
    /// proxy's `CONNECT` is one too.
    Sending,
    /// A connection to a server's or a proxy's address begins.
    Connecting,
    /// The operation ended well, with a count of bytes for a read, and for a write where WinHTTP
    /// gives one.
    Done(Operation, Option<u32>),
    /// The operation that ran failed, with a Win32 error.
    Failed(u32),
}

impl Report {
    /// The report of the callback's `status`; `None` for one the half does not read. `len` is the
    /// callback's length, and `number` reads the `DWORD` its pointer leads to, if it does: the
    /// bytes written, or the error.
    pub(crate) fn of(
        status: u32,
        len: u32,
        number: impl FnOnce() -> Option<u32>,
    ) -> Option<Report> {
        Some(match status {
            status::CONNECTING_TO_SERVER => Report::Connecting,
            status::SENDING_REQUEST => Report::Sending,
            status::SENDREQUEST_COMPLETE => Report::Done(Operation::Send, None),
            status::WRITE_COMPLETE => Report::Done(Operation::Write, number()),
            status::HEADERS_AVAILABLE => Report::Done(Operation::Receive, None),
            status::READ_COMPLETE => Report::Done(Operation::Read, Some(len)),
            status::REQUEST_ERROR => Report::Failed(number().unwrap_or(INTERNAL)),
            _ => return None,
        })
    }
}

/// A request's own bounds, counted from its start.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Bounds {
    start: Instant,
    connect: Duration,
    deadline: Duration,
}

impl Bounds {
    /// The bounds of `task`, from now on.
    pub(crate) fn starting_now(task: &TaskSpec) -> Bounds {
        let ms = |ms: u32| Duration::from_millis(u64::from(ms));
        Bounds {
            start: Instant::now(),
            connect: ms(task.connect_timeout_ms),
            deadline: ms(task.deadline_ms),
        }
    }

    /// These bounds for a second try that begins after `elapsed`: the connect bound begins anew, and
    /// the deadline stays the call's.
    pub(crate) fn connecting_anew(self, elapsed: Duration) -> Bounds {
        Bounds {
            connect: self.connect.saturating_add(elapsed),
            ..self
        }
    }

    /// The time since the start.
    pub(crate) fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    /// The time left after `elapsed`: to the deadline, and until the connection is there to the
    /// connect bound too.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::Timeout`] when one passed.
    pub(crate) fn left(
        &self,
        elapsed: Duration,
        is_connected: bool,
    ) -> Result<Duration, ErrorCode> {
        let bound = if is_connected {
            self.deadline
        } else {
            self.deadline.min(self.connect)
        };
        bound
            .checked_sub(elapsed)
            .filter(|left| !left.is_zero())
            .ok_or(ErrorCode::Timeout)
    }
}

#[derive(Default)]
struct Record {
    /// The operation that runs; its report has not come.
    running: Option<Operation>,
    /// How the last operation ended, until it is read.
    ended: Option<Result<Option<u32>, u32>>,
    is_connected: bool,
    /// A connection was made for the request: it is on none that an earlier one kept.
    is_new: bool,
    /// See [`Progress::needs_a_new_connection`].
    needs_new: bool,
    /// It needed one and was about to go out on another: it is being closed.
    is_refused: bool,
    /// See [`Progress::give_up`].
    is_given_up: bool,
    /// See [`Progress::lost_a_kept_connection`].
    has_lost_kept: bool,
    /// The request must go out once; whether it has a body.
    once: Option<bool>,
    /// Whether that whole request is out and its answer has not come: a sending or a new connection
    /// is a repeat then.
    is_out: bool,
    was_resent: bool,
    /// The [`Report::Sending`] so far, for the tests that ask whether this Windows gives any.
    #[cfg(test)]
    sendings: u32,
    /// Connections that begin are not seen, as if the request had been given a kept one.
    #[cfg(test)]
    is_blind: bool,
}

impl Record {
    /// Whether `report` says that the request goes out on a connection that was not made for it,
    /// though it needs one that was. The end of the send counts too, for a Windows that reports no
    /// sending: the headers are out then, and the body is not.
    fn has_to_close(&self, report: Report) -> bool {
        let is_out = matches!(report, Report::Sending | Report::Done(Operation::Send, _));
        is_out && self.needs_new && !self.is_new && !self.is_refused
    }
}

/// One request's progress.
#[derive(Default)]
pub(crate) struct Progress {
    record: Mutex<Record>,
    changed: Condvar,
}

impl Progress {
    /// Starts `operation` with `call`, whose error is a Win32 error. The report can come before
    /// `call` returns, on this thread too.
    ///
    /// # Errors
    ///
    /// The error of `call`, after which no report comes; `ERROR_WINHTTP_INCORRECT_HANDLE_STATE`,
    /// with nothing called, while another operation runs.
    pub(crate) fn start(
        &self,
        operation: Operation,
        call: impl FnOnce() -> Result<(), u32>,
    ) -> Result<(), u32> {
        {
            let mut record = self.lock();
            if record.running.is_some() {
                return Err(INCORRECT_STATE);
            }
            record.running = Some(operation);
            record.ended = None;
            record.is_out |= operation == Operation::Receive && record.once.is_some();
        }
        let started = call();
        if started.is_err() {
            self.lock().running = None;
        }
        started
    }

    /// Whether no operation runs, so WinHTTP does not use the request's buffer.
    pub(crate) fn is_idle(&self) -> bool {
        self.lock().running.is_none()
    }

    #[cfg(test)]
    pub(crate) fn sendings(&self) -> u32 {
        self.lock().sendings
    }

    /// The request must go out once: one that goes out again is given up. It is looked for from the
    /// moment all of it is out, its body too when it has one, to the moment its answer is there.
    pub(crate) fn send_once(&self, has_body: bool) {
        self.lock().once = Some(has_body);
    }

    /// The request must go out on a connection made for it. WinHTTP reports a connection's start and
    /// then, before any byte of a request is out, the sending. A sending with no start before it is on
    /// a kept connection, and [`take`](Self::take) says then that the request has to be closed.
    pub(crate) fn needs_a_new_connection(&self) {
        self.lock().needs_new = true;
    }

    #[cfg(test)]
    pub(crate) fn hide_new_connections(&self) {
        self.lock().is_blind = true;
    }

    /// Whether the request failed on a connection that an earlier one kept, before any of its answer:
    /// the server had closed it, or closed it then.
    pub(crate) fn lost_a_kept_connection(&self) -> bool {
        self.lock().has_lost_kept
    }

    /// The request was closed because of what [`take`](Self::take) said: its wait ends with
    /// [`ErrorCode::Io`]. Said after the close, so that the pool thread does not let go of the
    /// request before.
    pub(crate) fn give_up(&self) {
        self.lock().is_given_up = true;
        self.changed.notify_all();
    }

    /// Wakes the thread in [`wait`](Self::wait), which looks at its `should_stop` again.
    pub(crate) fn wake(&self) {
        // Taken and let go: a thread that has looked at `should_stop` is in its wait then.
        drop(self.lock());
        self.changed.notify_all();
    }

    /// A report from WinHTTP, on any thread. One for an operation that does not run changes
    /// nothing. Whether the request has to be closed now, before the report returns: it needs a new
    /// connection and has none. It is said once; [`give_up`](Self::give_up) follows the close.
    pub(crate) fn take(&self, report: Report) -> bool {
        let mut record = self.lock();
        record.is_new |= report == Report::Connecting;
        #[cfg(test)]
        {
            record.is_new &= !record.is_blind;
        }
        if record.has_to_close(report) {
            record.is_refused = true;
            return true;
        }
        match report {
            Report::Sending => {
                #[cfg(test)]
                {
                    record.sendings += 1;
                }
                record.is_connected = true;
                record.was_resent |= record.is_out;
            }
            // The connection of a request that goes out once is not kept, so WinHTTP needs another
            // to send it again.
            Report::Connecting if record.is_out => record.was_resent = true,
            Report::Done(operation, count) if record.running == Some(operation) => {
                record.is_connected = true;
                record.running = None;
                record.ended = Some(Ok(count));
                record.is_out = operation == Operation::Send && record.once == Some(false);
            }
            Report::Failed(error) if record.running.is_some() => {
                let had_no_answer =
                    matches!(record.running, Some(Operation::Send | Operation::Receive));
                record.has_lost_kept = had_no_answer
                    && !record.is_new
                    && !record.is_refused
                    && UNANSWERED.contains(&error);
                record.running = None;
                record.ended = Some(Err(error));
            }
            Report::Done(..) | Report::Failed(_) | Report::Connecting => return false,
        }
        drop(record);
        self.changed.notify_all();
        false
    }

    /// Waits for the operation that was started; its count of bytes. It sleeps until a report, a
    /// [`wake`](Self::wake) or a bound.
    ///
    /// # Errors
    ///
    /// The code of its error, [`ErrorCode::Timeout`] past a bound, and [`ErrorCode::Io`] once
    /// `should_stop` says so, a request that must go out once goes out again, or one that needs a new
    /// connection has none. The operation can still run then: the caller closes the request.
    pub(crate) fn wait(
        &self,
        bounds: &Bounds,
        should_stop: impl Fn() -> bool,
    ) -> Result<Option<u32>, ErrorCode> {
        let mut record = self.lock();
        loop {
            if should_stop() || record.was_resent || record.is_given_up {
                return Err(ErrorCode::Io);
            }
            // Before the result is read, so a server that never stops sending ends here too.
            let left = bounds.left(bounds.elapsed(), record.is_connected)?;
            if let Some(ended) = record.ended.take() {
                return ended.map_err(code_of);
            }
            record = self
                .changed
                .wait_timeout(record, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Locks the record. A poisoned lock is recovered: each change under it is whole.
    fn lock(&self) -> MutexGuard<'_, Record> {
        self.record.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
