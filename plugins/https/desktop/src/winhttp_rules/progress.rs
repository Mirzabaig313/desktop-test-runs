//! One request's progress, shared by the pool thread that runs it and WinHTTP's threads that report
//! on it: which operation runs, how it ended, and the waits with their bounds.
//!
//! One operation runs at a time ([`Progress::start`]), and WinHTTP uses the request's buffer only
//! while one does. No call of WinHTTP is made under the record's lock.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use framebind_plugin_https::platform::{ErrorCode, TaskSpec};

use super::codes::{INCORRECT_STATE, INTERNAL, UNANSWERED, code_of};

/// `WINHTTP_CALLBACK_STATUS_*` of `winhttp.h`.
pub(crate) mod status {
    pub(crate) const CONNECTING_TO_SERVER: u32 = 0x4;
    pub(crate) const CONNECTED_TO_SERVER: u32 = 0x8;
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
    Send,
    Write,
    Receive,
    Read,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Report {
    /// The connection and its TLS handshake are done, and the request starts to go out. With a
    /// proxy, the `CONNECT` that names the server's host and port can be out before.
    Sending,
    /// A connection to a server's or a proxy's address begins. It can fail, and the next address be
    /// tried.
    Connecting,
    /// That connection is there, before any TLS.
    Connected,
    /// The operation ended well, with a count of bytes for a read, and for a write where WinHTTP
    /// gives one.
    Done(Operation, Option<u32>),
    /// The operation that ran failed, with a Win32 error.
    Failed(u32),
}

impl Report {
    /// `None` for a `status` the half does not use. `len` is the callback's length. `number` reads
    /// the `DWORD` its pointer leads to, if any: the bytes written, or the error.
    pub(crate) fn of(
        status: u32,
        len: u32,
        number: impl FnOnce() -> Option<u32>,
    ) -> Option<Report> {
        Some(match status {
            status::CONNECTING_TO_SERVER => Report::Connecting,
            status::CONNECTED_TO_SERVER => Report::Connected,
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
    pub(crate) fn starting_now(task: &TaskSpec) -> Bounds {
        let ms = |ms: u32| Duration::from_millis(u64::from(ms));
        Bounds {
            start: Instant::now(),
            connect: ms(task.connect_timeout_ms),
            deadline: ms(task.deadline_ms),
        }
    }

    /// These bounds for a second try that begins after `elapsed`. The connect bound begins anew,
    /// and the deadline stays the call's.
    pub(crate) fn connecting_anew(self, elapsed: Duration) -> Bounds {
        Bounds {
            connect: self.connect.saturating_add(elapsed),
            ..self
        }
    }

    pub(crate) fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    /// The time left after `elapsed` to the deadline, and to the connect bound too until the
    /// connection is there.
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Made {
    #[default]
    None,
    /// The last one that was begun is not there, or failed.
    Begun,
    There,
}

#[derive(Default)]
struct Record {
    /// The operation whose report has not come.
    running: Option<Operation>,
    /// The thread whose call starts it, until that call returned.
    caller: Option<ThreadId>,
    /// How the last operation ended, until it is read.
    ended: Option<Result<Option<u32>, u32>>,
    is_connected: bool,
    made: Made,
    /// See [`Progress::needs_a_new_connection`].
    needs_new: bool,
    /// It must not go on ([`Record::has_to_close`]). It is being closed, and no report of it
    /// counts.
    is_refused: bool,
    /// See [`Progress::give_up`].
    is_given_up: bool,
    /// See [`Progress::lost_a_kept_connection`].
    has_lost_kept: bool,
    /// Set when the request must go out once: whether it has a body.
    once: Option<bool>,
    /// That whole request is out and its answer has not come. A sending or a new connection is a
    /// repeat then.
    is_out: bool,
    /// Counts [`Report::Sending`], for tests that ask whether this Windows gives any.
    #[cfg(test)]
    sendings: u32,
    /// Ignores connections that begin, as if the request had been given a kept one.
    #[cfg(test)]
    is_blind: bool,
}

impl Record {
    /// Whether `report` says that the request must not go on, for one of two reasons:
    ///
    /// - It must go out once, and goes out a second time. Its connection is not kept, so WinHTTP
    ///   sends it again on a new one or reports that it sends.
    /// - It needs a connection made for it, and goes out on another. The end of the send counts
    ///   there too, for a Windows that reports no sending: the headers are out then, and the body
    ///   is not.
    fn has_to_close(&self, report: Report) -> bool {
        let is_again = self.is_out && matches!(report, Report::Sending | Report::Connecting);
        let goes_out = matches!(report, Report::Sending | Report::Done(Operation::Send, _));
        let is_on_kept = goes_out && self.needs_new && self.made != Made::There;
        is_again || is_on_kept
    }

    /// Whether the request can be closed in the report that runs on this thread. No other thread
    /// may be about to use its handle: a call of [`Progress::start`] that did not return may not
    /// have begun either. While the send runs this is safe, as every report of a request comes from
    /// inside that call or after it.
    fn can_close_here(&self) -> bool {
        self.running == Some(Operation::Send)
            || self
                .caller
                .is_none_or(|caller| caller == thread::current().id())
    }

    /// Takes the end of the operation that ran. False when `report` is not one.
    fn has_ended(&mut self, report: Report) -> bool {
        match report {
            // WinHTTP can still report the operation as done after the handle was closed.
            Report::Done(operation, count)
                if self.running == Some(operation) && !self.is_refused =>
            {
                self.is_connected = true;
                self.ended = Some(Ok(count));
                self.is_out = operation == Operation::Send && self.once == Some(false);
            }
            Report::Failed(error) if self.running.is_some() => {
                let had_no_answer =
                    matches!(self.running, Some(Operation::Send | Operation::Receive));
                self.has_lost_kept = had_no_answer
                    && self.made == Made::None
                    && !self.is_refused
                    && UNANSWERED.contains(&error);
                self.ended = Some(Err(error));
            }
            _ => return false,
        }
        self.running = None;
        true
    }

    /// The code of the Win32 error `error`. [`ErrorCode::Connect`] says that nothing was sent,
    /// which is wrong for a request that must go out once and began to.
    fn code_of(&self, error: u32) -> ErrorCode {
        match code_of(error) {
            ErrorCode::Connect if self.once.is_some() && self.is_connected => ErrorCode::Io,
            code => code,
        }
    }
}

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
    /// The error of `call`, after which no report comes. `ERROR_WINHTTP_INCORRECT_HANDLE_STATE`,
    /// with nothing called, while another operation runs and for a request that is being closed.
    pub(crate) fn start(
        &self,
        operation: Operation,
        call: impl FnOnce() -> Result<(), u32>,
    ) -> Result<(), u32> {
        {
            let mut record = self.lock();
            if record.running.is_some() || record.is_refused {
                return Err(INCORRECT_STATE);
            }
            record.running = Some(operation);
            record.caller = Some(thread::current().id());
            record.ended = None;
            record.is_out |= operation == Operation::Receive && record.once.is_some();
        }
        let started = call();
        let mut record = self.lock();
        record.caller = None;
        if started.is_err() {
            record.running = None;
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

    /// From now on the request must go out once, and one that WinHTTP sends again is closed. That
    /// is looked for from the moment all of it is out, its body too, until its answer is there.
    pub(crate) fn send_once(&self, has_body: bool) {
        self.lock().once = Some(has_body);
    }

    /// From now on the request must go out on a connection made for it. For a new connection
    /// WinHTTP reports its start and that it is there, before any byte of the request is out. A
    /// sending without both before it is on another connection.
    pub(crate) fn needs_a_new_connection(&self) {
        self.lock().needs_new = true;
    }

    #[cfg(test)]
    pub(crate) fn was_given_up(&self) -> bool {
        self.lock().is_given_up
    }

    #[cfg(test)]
    pub(crate) fn hide_new_connections(&self) {
        self.lock().is_blind = true;
    }

    /// Whether the request failed on a kept connection before any of its answer came: the server
    /// had closed the connection, or closed it then.
    pub(crate) fn lost_a_kept_connection(&self) -> bool {
        self.lock().has_lost_kept
    }

    /// The code of the Win32 error `error`, which a call for this request returned.
    pub(crate) fn code_of(&self, error: u32) -> ErrorCode {
        self.lock().code_of(error)
    }

    /// Ends the wait of a request that was closed because of [`take`](Self::take) with
    /// [`ErrorCode::Io`]. Call it after the close, so that the pool thread does not release the
    /// request before.
    pub(crate) fn give_up(&self) {
        self.lock().is_given_up = true;
        self.changed.notify_all();
    }

    /// Wakes the thread in [`wait`](Self::wait), which then asks its `should_stop` again.
    pub(crate) fn wake(&self) {
        // Taken and released, so that a thread that has asked `should_stop` is in its wait by now.
        drop(self.lock());
        self.changed.notify_all();
    }

    /// Takes a report from WinHTTP, on any thread. One for an operation that does not run changes
    /// nothing.
    ///
    /// Returns whether the caller has to close the request now, before the report returns: it goes
    /// out a second time and must not, or it needs a new connection and has none. This is true
    /// once, and [`give_up`](Self::give_up) must follow the close. Where a close here is not safe,
    /// the request is given up at once, and the pool thread closes it.
    pub(crate) fn take(&self, report: Report) -> bool {
        let mut record = self.lock();
        if !record.is_refused && record.has_to_close(report) {
            record.is_refused = true;
            let closes = record.can_close_here();
            record.is_given_up = !closes;
            drop(record);
            self.changed.notify_all();
            return closes;
        }
        let has_changed = match report {
            Report::Connecting => {
                record.made = Made::Begun;
                false
            }
            Report::Connected => {
                record.made = Made::There;
                #[cfg(test)]
                if record.is_blind {
                    record.made = Made::Begun;
                }
                false
            }
            Report::Sending => {
                #[cfg(test)]
                {
                    record.sendings += 1;
                }
                record.is_connected = true;
                true
            }
            Report::Done(..) | Report::Failed(_) => record.has_ended(report),
        };
        drop(record);
        if has_changed {
            self.changed.notify_all();
        }
        false
    }

    /// Waits for the operation that was started, and returns its count of bytes. It sleeps until a
    /// report, a [`wake`](Self::wake) or a bound.
    ///
    /// # Errors
    ///
    /// The code of its error, [`ErrorCode::Timeout`] past a bound, and [`ErrorCode::Io`] once
    /// `should_stop` says so or the request was given up. The operation can still run then: the
    /// caller closes the request.
    pub(crate) fn wait(
        &self,
        bounds: &Bounds,
        should_stop: impl Fn() -> bool,
    ) -> Result<Option<u32>, ErrorCode> {
        let mut record = self.lock();
        loop {
            if should_stop() || record.is_given_up {
                return Err(ErrorCode::Io);
            }
            // Before the result is read, so that a server that never stops sending ends here too.
            let left = bounds.left(bounds.elapsed(), record.is_connected)?;
            if let Some(ended) = record.ended.take() {
                return ended.map_err(|error| record.code_of(error));
            }
            record = self
                .changed
                .wait_timeout(record, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// A poisoned lock is taken over: each change under it is whole.
    fn lock(&self) -> MutexGuard<'_, Record> {
        self.record.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
