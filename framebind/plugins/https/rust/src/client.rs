//! `Https::send`: the one call an app makes, from a worker thread, with a cancel token.

use std::time::Duration;

use framebind_core::plugin::CancelToken;

use crate::error::HttpsError;
use crate::request::{self, Request};
use crate::response::Response;
use crate::{Https, wire};

impl Https {
    /// Any thread but the UI thread: checks the request, sends it, and returns any status, or
    /// the error; a cancelled token ends the call at once and closes its connection.
    ///
    /// The checks run first, so a refused request sends nothing, whatever the token. The
    /// encoded request goes into the call on the sensitive channel, which wipes it once handed
    /// over or refused. The call waits at most the request's deadline, else the
    /// configuration's: the same value the request carries to the platform half. When it runs
    /// out, or `cancel` is cancelled meanwhile, the platform half is told to stop the call.
    ///
    /// Several threads may call at once, each with its own deadline and reply. The platform
    /// half runs a bounded number of calls at once (on Android `HttpsPlugin`'s `concurrency`, 2
    /// unless the app passes 1 to 8) and the rest wait in its queue; the wait counts toward the
    /// deadline, so a call queued behind calls stalled in a DNS lookup can time out before it
    /// reaches the network. On Android a lookup that waits on the resolver holds its thread,
    /// even after a cancel or a timeout ends its call, so as many stalled lookups as the
    /// concurrency hold every later call until one returns; a higher concurrency keeps more
    /// threads free for the calls behind them.
    ///
    /// The queue also bounds the bytes that wait: a call that must wait is queued when no
    /// payload bytes wait or when the waiting bytes plus its own encoded request stay within
    /// 16 MiB (the host's `MAX_QUEUED_BYTES`), and is otherwise answered `HttpsError::Busy` at
    /// once, with nothing sent; bytes leave the count when their call starts to run. So with
    /// every thread busy and one 10 MiB upload waiting, a second 10 MiB upload is `Busy`. A
    /// call that finds the queue full (1,024 waiting calls) is `Busy` too.
    ///
    /// The request's URL, header values and body are wiped once it is encoded, before the
    /// wait; its `Debug` and the response's show no URL path, query, header value or body.
    ///
    /// # Errors
    ///
    /// `HttpsError::Refused` when a check refuses the request, with nothing sent;
    /// `HttpsError::Cancelled` when `cancel` was or becomes cancelled (the request may have
    /// reached the server); `HttpsError::Timeout` when the deadline runs out;
    /// `HttpsError::Malformed` when the reply does not decode; and the error the channel or the
    /// platform half answers, as `HttpsError` maps it (`Closed` once the host is gone,
    /// `Unavailable` with no platform half registered).
    ///
    /// # Panics
    ///
    /// In debug builds, when called on the UI thread, which never waits on another thread
    /// (`BlockingChannel::call_with` asserts it).
    pub fn send(&self, request: Request, cancel: &CancelToken) -> Result<Response, HttpsError> {
        let checked = request::check(&request, &self.config).map_err(HttpsError::Refused)?;
        let deadline = Duration::from_millis(u64::from(checked.deadline_ms));
        let max_body_bytes = checked.max_body_bytes;
        let payload = wire::encode(&checked).finish();
        // The request's secrets are in the payload now, which the channel wipes: let go of the
        // request before the wait, which may last the whole deadline.
        let kept = request.into_kept();
        let reply = self
            .channel
            .call_with(wire::SEND, payload, deadline, cancel)
            .map_err(HttpsError::from_plugin)?;
        wire::decode_reply(reply, &kept, max_body_bytes)
    }
}
