//! The steps of one request, in their order, over the calls of WinHTTP: the headers out, the body
//! out piece by piece, the response's head in, its body in. Each step is made once.

use std::sync::Arc;

use framebind_plugin_https::platform::{ErrorCode, TaskSpec};

use super::head::read_head;
use super::progress::{Bounds, Progress};
use super::settings::{decodes, is_get};
use super::text::WideText;
use crate::engine::{Exchange, Flow};

/// The size of the request's one buffer, in bytes, and so the longest piece of a body, sent or
/// read. Microsoft's `WinHttpReadData` page asks for 8 KiB or more.
pub(crate) const BUFFER_BYTES: usize = 64 * 1024;

/// Who sent the answer whose head came, as WinHTTP says it. A proxy that refuses a tunnel answers
/// before there is any TLS, so whoever holds the network can write that answer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Origin {
    /// `WINHTTP_OPTION_IS_PROXY_CONNECT_RESPONSE`.
    pub(crate) is_a_proxys: bool,
    /// Whether the request has a server's certificate, which WinHTTP checked: with none, the answer
    /// came over no TLS.
    pub(crate) has_certificate: bool,
}

impl Origin {
    /// Both have to say so.
    fn is_the_servers(self) -> bool {
        !self.is_a_proxys && self.has_certificate
    }
}

/// One request's calls of WinHTTP. Each of the first four starts its operation on the request's
/// [`Progress`], and answers a Win32 error when it does not start.
pub(crate) trait RequestCalls {
    /// Sends the headers, for a body of `body_len` bytes.
    fn send(&mut self, body_len: u32) -> Result<(), u32>;
    /// Sends `piece` of the body, at most [`BUFFER_BYTES`], from a copy of its own.
    fn write(&mut self, piece: &[u8]) -> Result<(), u32>;
    /// Waits for the response's head.
    fn receive(&mut self) -> Result<(), u32>;
    /// Reads a piece of the response's body into the buffer.
    fn read(&mut self) -> Result<(), u32>;
    /// Who sent the answer.
    fn origin(&mut self) -> Result<Origin, u32>;
    /// The response's status line and header lines.
    fn head(&mut self) -> Result<WideText, u32>;
    /// The first `len` bytes of the buffer; `None` while an operation runs or past its end.
    fn piece(&self, len: usize) -> Option<&[u8]>;
}

/// Sends `task` with the request that `open` makes, and hands the response to `exchange`. A `GET`
/// that found a kept connection dead goes out once more: `open`, given true, then makes a request
/// that takes no kept connection. No other request goes out twice.
///
/// # Errors
///
/// The code of a request that got no complete response, or of `open`.
pub(crate) fn run_task<C: RequestCalls>(
    task: &TaskSpec,
    exchange: &mut Exchange<'_>,
    mut open: impl FnMut(bool) -> Result<(C, Arc<Progress>), ErrorCode>,
) -> Result<(), ErrorCode> {
    let bounds = Bounds::starting_now(task);
    let mut attempt = |is_again, bounds: &Bounds| {
        let (mut calls, progress) = open(is_again)?;
        let woken = Arc::clone(&progress);
        exchange.on_stop(Arc::new(move || woken.wake()));
        let ended = run(&mut calls, &progress, bounds, task, exchange);
        Ok((ended, progress.lost_a_kept_connection()))
    };
    let (ended, has_lost_kept) = attempt(false, &bounds)?;
    if ended.is_ok() || !has_lost_kept || !is_get(task) {
        return ended;
    }
    // A stop that came meanwhile ends it before its first step.
    attempt(true, &bounds.connecting_anew(bounds.elapsed()))?.0
}

/// Sends `task` with `calls`, whose reports come to `progress`, within `bounds`, and hands the
/// response to `exchange`.
///
/// # Errors
///
/// The code of a request that got no complete response.
pub(crate) fn run(
    calls: &mut dyn RequestCalls,
    progress: &Progress,
    bounds: &Bounds,
    task: &TaskSpec,
    exchange: &mut Exchange<'_>,
) -> Result<(), ErrorCode> {
    if exchange.should_stop() {
        return Err(ErrorCode::Io);
    }
    let body = task.body.as_ref().map_or(&[][..], |body| body.bytes());
    let body_len = u32::try_from(body.len()).map_err(|_| ErrorCode::Refused)?;
    let code_of = |error| progress.code_of(error);
    let wait = |exchange: &Exchange<'_>| progress.wait(bounds, || exchange.should_stop());

    if !is_get(task) {
        progress.send_once(!body.is_empty());
    }
    calls.send(body_len).map_err(code_of)?;
    wait(exchange)?;
    for piece in body.chunks(BUFFER_BYTES) {
        let written = calls.write(piece).map_err(code_of);
        match written.and_then(|()| wait(exchange)) {
            Ok(count) if is_whole(count, piece) => {}
            Ok(_) => return Err(ErrorCode::Io),
            // A server can answer and close before it read the whole body. Its answer, a 401 or a
            // 413, says why; with none, the next step fails in its turn.
            Err(ErrorCode::Io) if !exchange.should_stop() => break,
            Err(code) => return Err(code),
        }
    }
    calls.receive().map_err(code_of)?;
    wait(exchange)?;
    let origin = calls.origin().map_err(|_| ErrorCode::Io)?;
    if !origin.is_the_servers() {
        return Err(ErrorCode::Io);
    }
    let head = calls.head().map_err(code_of)?;
    let mut length = read_head(&head, decodes(task), exchange)?;
    drop(head);
    loop {
        calls.read().map_err(code_of)?;
        let count = wait(exchange)?.ok_or(ErrorCode::Io)?;
        let len = usize::try_from(count).map_err(|_| ErrorCode::Io)?;
        if len == 0 {
            return length.finish();
        }
        length.add(len);
        let piece = calls.piece(len).ok_or(ErrorCode::Io)?;
        if exchange.body(piece) == Flow::Abort {
            return Err(ErrorCode::Io);
        }
    }
}

/// Whether `count`, the bytes WinHTTP says it wrote, is the whole `piece`. A report with no count
/// says that the write succeeded, which is enough.
fn is_whole(count: Option<u32>, piece: &[u8]) -> bool {
    count.is_none_or(|count| usize::try_from(count) == Ok(piece.len()))
}
