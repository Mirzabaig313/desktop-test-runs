use std::time::Duration;

use framebind_core::plugin::CancelToken;

use crate::error::HttpsError;
use crate::request::{self, Request};
use crate::response::Response;
use crate::{Https, wire};

impl Https {
    /// Checks `request`, sends it, and returns the response with any status. Call it on any thread
    /// but the UI thread.
    ///
    /// It blocks until the reply, the deadline, or a cancel of `cancel`, which ends the call at
    /// once and closes its connection. The deadline is the request's own, else the configuration's.
    /// A refused request sends nothing. The request's URL, header values and body are wiped once it
    /// is encoded, before the wait.
    ///
    /// Several threads may call at once. The platform half runs a bounded number of calls (its
    /// concurrency, 2 by default), and the rest wait in a queue. That wait counts toward the
    /// deadline. On Android a stalled DNS lookup holds its thread even after its call was cancelled
    /// or timed out, so as many stalled lookups as the concurrency hold up every later call.
    ///
    /// The queue is bounded too. It takes a call when no payload bytes wait, or when the waiting
    /// bytes plus its own encoded request stay within 16 MiB, and at most 1,024 calls. Otherwise
    /// the call is answered [`HttpsError::Busy`] at once, with nothing sent. So with every thread
    /// busy and one 10 MiB upload waiting, a second 10 MiB upload is `Busy`.
    ///
    /// # Errors
    ///
    /// [`HttpsError::Refused`] when a check refuses the request, with nothing sent. After
    /// [`HttpsError::Cancelled`], [`HttpsError::Timeout`] and [`HttpsError::Io`] the request may
    /// have reached the server. The variants' docs describe the rest.
    ///
    /// # Panics
    ///
    /// In debug builds, when called on the UI thread.
    pub fn send(&self, request: Request, cancel: &CancelToken) -> Result<Response, HttpsError> {
        let checked = request::check(&request, &self.config).map_err(HttpsError::Refused)?;
        let deadline = Duration::from_millis(u64::from(checked.deadline_ms));
        let max_body_bytes = checked.max_body_bytes;
        let payload = wire::encode(&checked).finish();
        // The payload holds the request's secrets now, and the channel wipes it. Drop the request
        // before the wait, which may last the whole deadline.
        let kept = request.into_kept();
        let reply = self
            .channel
            .call_with(wire::SEND, payload, deadline, cancel)
            .map_err(HttpsError::from_plugin)?;
        wire::decode_reply(reply, &kept, max_body_bytes)
    }
}
