//! One request's response, built from what the platform's client hands over: header lines, then
//! body chunks. Every byte is hostile input, checked here before it reaches the reply.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_plugin_https::MAX_KEPT_VALUE_BYTES;
use framebind_plugin_https::platform::{ErrorCode, ReplyWriter};
use framebind_text::unwind::drop_panic_payload;
use zeroize::Zeroizing;

/// The most bytes of header lines one call reads, over every response it gets: a proxy's, an
/// informational one's and the trailers included. Past it the call is answered `ErrorCode::Io`.
/// libcurl's own cap in newer versions is the same (`MAX_HTTP_RESP_HEADER_SIZE`).
pub(crate) const MAX_RESPONSE_HEADER_BYTES: usize = 300 * 1024;

/// Run to wake the thread of a stopped transfer.
pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

/// Tells a running transfer to stop. Set by a cancel or the close, never unset.
#[derive(Default)]
pub(crate) struct Stop {
    is_set: AtomicBool,
    wake: Mutex<Option<Wake>>,
}

impl Stop {
    /// Wakes the transfer too, which looks at the flag before it sleeps and when it wakes.
    pub(crate) fn set(&self) {
        self.is_set.store(true, Ordering::SeqCst);
        let wake = self.lock().clone();
        // With the lock free, as this is the client's code.
        if let Some(wake) = wake {
            wake();
        }
    }

    fn is_set(&self) -> bool {
        self.is_set.load(Ordering::SeqCst)
    }

    /// A poisoned lock is taken over: only a clone and a swap run under it.
    fn lock(&self) -> MutexGuard<'_, Option<Wake>> {
        self.wake.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    Continue,
    Abort,
}

enum KeptValue {
    Absent,
    Value(Zeroizing<String>),
    /// The last value sent is over its cap or is not UTF-8.
    Bad,
}

struct Head {
    status: i64,
    /// The blank line has not come yet.
    is_open: bool,
    /// One for each kept name, in the request's order.
    kept: Vec<KeptValue>,
    /// The body length it names, a hint only. 0 for none.
    length_hint: usize,
    /// The last line gave a kept value.
    last_was_kept: bool,
}

/// One call's response. The pool thread makes it, lends it to the client for the time of the
/// request, and takes the reply out of it.
pub(crate) struct Exchange<'a> {
    names: &'a [String],
    cap: u32,
    stop: &'a Stop,
    header_bytes: usize,
    head: Option<Head>,
    /// The reply, from the first byte of the body on.
    writer: Option<ReplyWriter>,
    /// Why the half gave the request up. The first reason stays.
    fault: Option<ErrorCode>,
    /// Makes the next entry point panic inside its catch.
    #[cfg(test)]
    pub(crate) panic_next: bool,
}

impl<'a> Exchange<'a> {
    /// `names` are the headers to keep, and `cap` is the body cap.
    pub(crate) fn new(names: &'a [String], cap: u32, stop: &'a Stop) -> Exchange<'a> {
        Exchange {
            names,
            cap,
            stop,
            header_bytes: 0,
            head: None,
            writer: None,
            fault: None,
            #[cfg(test)]
            panic_next: false,
        }
    }

    /// Runs `wake` when the call is cancelled or the host closes, on the host's control thread, so
    /// it must return at once. A client that sleeps gives one, then looks at
    /// [`should_stop`](Self::should_stop) before it sleeps.
    #[cfg(any(test, target_os = "windows"))]
    pub(crate) fn on_stop(&self, wake: Wake) {
        *self.stop.lock() = Some(wake);
    }

    #[cfg_attr(
        not(any(test, target_os = "linux", target_os = "windows")),
        expect(dead_code, reason = "no client on this system")
    )]
    pub(crate) fn should_stop(&self) -> bool {
        self.stop.is_set()
    }

    /// Reads one whole header line with its line end. A status line starts a response, and a blank
    /// line ends its headers. A line after the blank one is a trailer, which is ignored.
    #[cfg_attr(
        not(any(test, target_os = "linux", target_os = "windows")),
        expect(dead_code, reason = "no client on this system")
    )]
    pub(crate) fn header(&mut self, line: &[u8]) -> Flow {
        self.guarded(|exchange| exchange.read_line(line))
    }

    /// Reads one chunk of the body, after the client undid any content encoding.
    #[cfg_attr(
        not(any(test, target_os = "linux", target_os = "windows")),
        expect(dead_code, reason = "no client on this system")
    )]
    pub(crate) fn body(&mut self, chunk: &[u8]) -> Flow {
        self.guarded(|exchange| {
            exchange.open_reply()?;
            let writer = exchange.writer.as_mut().ok_or(ErrorCode::Io)?;
            writer.push_body(chunk).map_err(|fault| fault.error_code())
        })
    }

    /// Runs one entry point, unless the request is given up already. An error or a panic gives it
    /// up. A client in C calls these, so no panic may leave here.
    fn guarded(&mut self, step: impl FnOnce(&mut Self) -> Result<(), ErrorCode>) -> Flow {
        if self.fault.is_some() || self.stop.is_set() {
            return Flow::Abort;
        }
        let done = catch_unwind(AssertUnwindSafe(|| {
            #[cfg(test)]
            assert!(!std::mem::take(&mut self.panic_next), "a test's fault");
            step(self)
        }));
        let fault = match done {
            Ok(Ok(())) => return Flow::Continue,
            Ok(Err(code)) => code,
            Err(payload) => {
                drop_panic_payload(payload);
                ErrorCode::Io
            }
        };
        self.fault = Some(fault);
        // Wiped as it drops.
        self.writer = None;
        Flow::Abort
    }

    fn read_line(&mut self, line: &[u8]) -> Result<(), ErrorCode> {
        self.header_bytes = self.header_bytes.saturating_add(line.len());
        if self.header_bytes > MAX_RESPONSE_HEADER_BYTES {
            return Err(ErrorCode::Io);
        }
        if self.writer.is_some() {
            return Ok(());
        }
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.starts_with(b"HTTP/") {
            let status = status_of(line).ok_or(ErrorCode::Io)?;
            self.head = Some(Head {
                status,
                is_open: true,
                kept: self.names.iter().map(|_| KeptValue::Absent).collect(),
                length_hint: 0,
                last_was_kept: false,
            });
            return Ok(());
        }
        let names = self.names;
        match self.head.as_mut().filter(|head| head.is_open) {
            Some(head) => head.read_field(names, line),
            None => Ok(()),
        }
    }

    /// Makes the reply of the response whose headers ended, if it is not made yet.
    fn open_reply(&mut self) -> Result<(), ErrorCode> {
        if self.writer.is_some() {
            return Ok(());
        }
        let head = self.head.as_ref().filter(|head| !head.is_open);
        self.writer = Some(head.ok_or(ErrorCode::Io)?.reply(self.cap)?);
        Ok(())
    }

    /// The reply once the client ended the request with `ended`. The half's own reason comes before
    /// the client's.
    pub(crate) fn finish(mut self, ended: Result<(), ErrorCode>) -> Result<ReplyWriter, ErrorCode> {
        if let Some(fault) = self.fault {
            return Err(fault);
        }
        ended?;
        if self.stop.is_set() {
            return Err(ErrorCode::Io);
        }
        // A response with no body.
        self.open_reply()?;
        self.writer.take().ok_or(ErrorCode::Io)
    }
}

impl Head {
    /// Reads a line between the status line and the blank one, without its line end.
    fn read_field(&mut self, names: &[String], line: &[u8]) -> Result<(), ErrorCode> {
        if line.is_empty() {
            self.is_open = false;
            return Ok(());
        }
        if line[0] == b' ' || line[0] == b'\t' {
            // A folded header goes on. A kept value in part is no value.
            return if self.last_was_kept {
                Err(ErrorCode::Io)
            } else {
                Ok(())
            };
        }
        self.last_was_kept = false;
        let Some((name, value)) = line.split_once(|&byte| byte == b':') else {
            return Ok(());
        };
        let value = trim_blanks(value);
        if name.eq_ignore_ascii_case(b"content-length") {
            self.length_hint = length_of(value);
        }
        for (kept, _) in self
            .kept
            .iter_mut()
            .zip(names)
            .filter(|(_, wanted)| wanted.as_bytes().eq_ignore_ascii_case(name))
        {
            self.last_was_kept = true;
            *kept = match std::str::from_utf8(value) {
                Ok(value) if value.len() <= MAX_KEPT_VALUE_BYTES => {
                    KeptValue::Value(Zeroizing::new(value.to_owned()))
                }
                _ => KeptValue::Bad,
            };
        }
        Ok(())
    }

    /// The reply this response starts, with an empty body.
    fn reply(&self, cap: u32) -> Result<ReplyWriter, ErrorCode> {
        let mut values = Vec::with_capacity(self.kept.len());
        for kept in &self.kept {
            values.push(match kept {
                KeptValue::Absent => None,
                KeptValue::Value(value) => Some(value.as_str()),
                KeptValue::Bad => return Err(ErrorCode::Io),
            });
        }
        ReplyWriter::new(self.status, &values, self.length_hint, cap)
            .map_err(|fault| fault.error_code())
    }
}

/// The status of `HTTP/<version> <three digits>`, with a space and any text after it or nothing.
/// The reply's writer checks its range.
fn status_of(line: &[u8]) -> Option<i64> {
    let (_, rest) = line.split_once(|&byte| byte == b' ')?;
    let (digits, after) = rest.split_at_checked(3)?;
    let ends = after.first().is_none_or(|&byte| byte == b' ');
    if !ends || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let value = |digit: &u8| i64::from(digit - b'0');
    Some(digits.iter().fold(0, |sum, digit| sum * 10 + value(digit)))
}

/// 0 for a `Content-Length` value that names no length.
fn length_of(value: &[u8]) -> usize {
    let text = std::str::from_utf8(value).unwrap_or("");
    text.parse().unwrap_or(0)
}

fn trim_blanks(mut value: &[u8]) -> &[u8] {
    while let [b' ' | b'\t', rest @ ..] | [rest @ .., b' ' | b'\t'] = value {
        value = rest;
    }
    value
}

/// Never shows a header or a byte of the body.
impl fmt::Debug for Exchange<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Exchange")
            .field("names", &self.names.len())
            .field("cap", &self.cap)
            .field("header_bytes", &self.header_bytes)
            .field("fault", &self.fault)
            .finish_non_exhaustive()
    }
}
