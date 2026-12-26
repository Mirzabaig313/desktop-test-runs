//! Checks a plugin crate's tests share: its `Channel` against its manifest and its limit, the
//! calls its fake native side got, a reply as the call returns it, and a scan of its sources for
//! logging calls. [`TestApp::install_announcing_native`](crate::TestApp::install_announcing_native)
//! and [`TestApp::deliver_plugins`](crate::TestApp::deliver_plugins) go with them. [`half`] runs a
//! platform half written in Rust with no host.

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

/// How long a blocking call of these checks waits for its reply, and a wait on a
/// [`HalfDriver`](half::HalfDriver) for its half: a hang guard, since the fake native side answers
/// at once and a wait on a half ends by the event it waits for.
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// A `Call` a native side got, borrowed from its [`Outgoing`]: the payload is not copied, so a
/// sensitive one is still wiped when the message drops.
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct SentCall<'a> {
    /// The call's id, which its reply and a later `Cancel` name.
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
    /// The call's numbers, channel and flag, and the payload's length, never its bytes.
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

/// The `Call`s among `sent`, in order, as [`TestNative::take`](crate::TestNative::take) returns
/// them; every other message is left out.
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

/// `reply` as a platform half's answer to a blocking call of `method` on `channel`: the
/// `Payload` the call returns, which holds `reply`'s own buffer (the same address and capacity),
/// as a decoder gets it. The app and the fake native side it is made with are gone when it
/// returns, so they free nothing later, and a test that counts wiped or freed blocks sees only
/// the reply's.
///
/// # Panics
///
/// When the call fails: the fake native side answers it with `reply`.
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
    // A blocking call on the UI thread trips a debug assertion.
    thread::spawn(move || handle.call(method, Vec::new(), CALL_TIMEOUT))
        .join()
        .expect("the caller returns")
        .expect("the fake native side answers")
}
