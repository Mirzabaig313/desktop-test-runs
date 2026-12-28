//! Checks for the tests of a plugin crate: its channel against its manifest, its message limit, its
//! calls and replies, and a scan for logging calls. [`half`] runs a platform half written in Rust
//! without a host.

mod contract;
pub mod half;
mod logging;

use std::fmt;
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{Channel, Outgoing, Payload, PluginError};

use crate::TestApp;

pub use contract::{assert_blocking_limit, assert_channel_contract, assert_channel_limit};
pub use logging::assert_no_logging;

/// How long these checks and a [`HalfDriver`](half::HalfDriver) wait before they fail instead of
/// hanging.
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// A `Call` that a native side got, borrowed from its [`Outgoing`]. The payload is not copied, so a
/// sensitive one is still wiped when the message drops.
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct SentCall<'a> {
    /// The call's id, which its reply and a `Cancel` name.
    pub id: u64,
    /// The channel's name.
    pub channel: &'static str,
    /// The method number.
    pub method: u32,
    /// Whether the channel is sensitive.
    pub sensitive: bool,
    /// The encoded arguments.
    pub payload: &'a [u8],
}

impl fmt::Debug for SentCall<'_> {
    /// Prints the payload's length, never its bytes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SentCall")
            .field("id", &self.id)
            .field("channel", &self.channel)
            .field("method", &self.method)
            .field("sensitive", &self.sensitive)
            .field("payload_len", &self.payload.len())
            .finish()
    }
}

/// The `Call`s in `sent`, in order. Get `sent` from [`TestNative::take`](crate::TestNative::take).
pub fn sent_calls(sent: &[Outgoing]) -> Vec<SentCall<'_>> {
    sent.iter()
        .filter_map(|message| match message {
            Outgoing::Call {
                id,
                channel,
                method,
                sensitive,
                payload,
            } => Some(SentCall {
                id: *id,
                channel,
                method: *method,
                sensitive: *sensitive,
                payload,
            }),
            _ => None,
        })
        .collect()
}

/// The [`Payload`] that a blocking call of `method` on `channel` returns for `reply`, as a plugin's
/// decoder gets it.
///
/// It holds `reply`'s own buffer, and the app used to make it is gone, so a test that counts wiped
/// or freed blocks sees only the reply's.
///
/// # Panics
///
/// When the call fails.
pub fn delivered(channel: Channel, method: u32, reply: Vec<u8>) -> Payload {
    let mut app = TestApp::bare();
    let answer = std::sync::Mutex::new(Some(reply));
    app.install_native(move |native| {
        native.answer(channel.name(), move |_, _| {
            let mut answer = answer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            answer.take().ok_or(PluginError::BadMessage)
        });
    });
    let handle = app.update(|| channel.blocking());
    // A blocking call on the UI thread fails a debug assertion.
    thread::spawn(move || handle.call(method, Vec::new(), CALL_TIMEOUT))
        .join()
        .expect("the caller returns")
        .expect("the fake native side answers")
}
