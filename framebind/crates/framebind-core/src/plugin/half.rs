//! Platform halves of plugins written in Rust instead of Kotlin or Swift.
//!
//! The core has the trait and the values that a host hands to a half. The threads and the routing
//! are in `framebind-host`'s `plugin_halves`.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use zeroize::Zeroizing;

use super::bridge::{PluginError, wipe};
use super::channel::Channel;

/// The most calls that one platform half runs at once ([`PlatformHalf::concurrency`]). A host
/// refuses a half that asks for more, or for 0.
pub const MAX_HALF_THREADS: usize = 8;

/// The error code for a platform half that panicked in `call` or dropped a [`HalfReply`] without an
/// answer. The Kotlin bridge uses the same code.
pub const HALF_FAILED_CODE: i32 = -1;

const PANICKED: &str = "panicked";

const NO_REPLY: &str = "no reply";

/// The platform half of a plugin, written in Rust. An app registers it on its `AppConfig`.
///
/// `call` runs on one of the half's own `framebind-plugin` threads. `cancel`, `listen`, `unlisten`,
/// `unrun` and `close` run on the host's `framebind-plugin-control` thread and should return
/// quickly. The host catches a panic in any method. After one in `call`, the call is answered with
/// [`HALF_FAILED_CODE`].
///
/// The half drops on the thread that lets go of it last, which can be the UI thread. Keep `Drop`
/// short and free of panics.
pub trait PlatformHalf: Send + Sync + 'static {
    /// The channel it answers, the same `Channel` value that the plugin's Rust half declares. Read
    /// once, on the UI thread, when the host starts. The host refuses messages that are over its
    /// limit or have another flag.
    fn channel(&self) -> Channel;

    /// How many calls run at once, from 1 to [`MAX_HALF_THREADS`]. Read once, on the UI thread,
    /// when the host starts. With 1 the calls run in arrival order. With more there is no order.
    fn concurrency(&self) -> usize {
        1
    }

    /// Runs one call. It may block, or keep the [`HalfReply`] ([`HalfCall::into_reply`]) and answer
    /// later from any thread.
    fn call(&self, call: HalfCall);

    /// The call `id` was cancelled. Stop its work if possible. Its reply is dropped.
    fn cancel(&self, id: u64) {
        let _ = id;
    }

    /// The first listener arrived. Send events through `events`, from any thread.
    fn listen(&self, events: HalfEvents) {
        drop(events);
    }

    /// The last listener left. Later events are dropped.
    fn unlisten(&self) {}

    /// Receives a call that was still waiting for a thread when the host closed. Runs before
    /// [`close`](Self::close), once per call in arrival order.
    ///
    /// The app has already been told `HostGone`, so a reply does nothing. A half that must act
    /// anyway, for example to take text off the screen, notes it here and acts in `close`.
    fn unrun(&self, call: HalfCall) {
        drop(call);
    }

    /// The host closed: stop all work. Pending calls have been answered with `HostGone`.
    ///
    /// A half that shows something outside the app's window has to remove it before this returns.
    /// On Windows, Linux and the Mac the process ends soon after. The host waits at most 500 ms for
    /// all halves together and closes them one after the other. Android, the iPhone and Mac
    /// Catalyst do not wait.
    fn close(&self) {}
}

/// One call to a platform half. A sensitive payload is wiped when the call is answered or dropped,
/// or when it hands its reply on ([`HalfCall::into_reply`]). A call dropped without an answer is
/// answered with [`HALF_FAILED_CODE`].
///
/// `Debug` prints the length of the payload only when the call is not sensitive.
pub struct HalfCall {
    id: u64,
    method: u32,
    /// Before `reply`, so that a dropped call wipes its payload before it answers.
    payload: CallBytes,
    reply: HalfReply,
}

/// Wiped when dropped if sensitive.
struct CallBytes {
    bytes: Vec<u8>,
    sensitive: bool,
}

impl Drop for CallBytes {
    fn drop(&mut self) {
        if self.sensitive {
            wipe(&mut self.bytes);
        }
    }
}

impl HalfCall {
    /// A call with the id `id`, answered through `reply`.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn new(
        id: u64,
        method: u32,
        sensitive: bool,
        payload: Vec<u8>,
        reply: HalfReply,
    ) -> HalfCall {
        HalfCall {
            id,
            method,
            payload: CallBytes {
                bytes: payload,
                sensitive,
            },
            reply,
        }
    }

    /// The id, which a later [`PlatformHalf::cancel`] names.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The method number, as the plugin defines it.
    pub fn method(&self) -> u32 {
        self.method
    }

    /// Whether the channel carries secrets.
    pub fn is_sensitive(&self) -> bool {
        self.payload.sensitive
    }

    /// The encoded arguments ([`codec`](crate::plugin::codec)).
    pub fn payload(&self) -> &[u8] {
        &self.payload.bytes
    }

    /// Takes the payload out without a copy and leaves an empty one. The bytes are wiped when the
    /// returned value drops, on every channel. Wipe any copy you make of a secret.
    pub fn take_payload(&mut self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(std::mem::take(&mut self.payload.bytes))
    }

    /// Whether the call was cancelled and its reply is no longer wanted.
    pub fn is_cancelled(&self) -> bool {
        self.reply.is_cancelled()
    }

    /// Answers the call and wipes a sensitive payload.
    pub fn reply(self, result: Result<Vec<u8>, PluginError>) {
        let HalfCall { payload, reply, .. } = self;
        drop(payload);
        reply.send(result);
    }

    /// Returns the reply handle, to answer later from any thread. A sensitive payload is wiped now.
    pub fn into_reply(self) -> HalfReply {
        let HalfCall { payload, reply, .. } = self;
        drop(payload);
        reply
    }
}

impl fmt::Debug for HalfCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("HalfCall");
        s.field("id", &self.id)
            .field("method", &self.method)
            .field("sensitive", &self.payload.sensitive);
        if self.payload.sensitive {
            return s.finish_non_exhaustive();
        }
        s.field("len", &self.payload.bytes.len()).finish()
    }
}

/// The host's end of an answer. Called at most once per call, from any thread.
///
/// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
pub type HalfAnswer = Arc<dyn Fn(u64, Result<Vec<u8>, PluginError>) + Send + Sync>;

/// Answers one call, once, from any thread.
///
/// When it is dropped without an answer, the call fails with [`HALF_FAILED_CODE`]. After the call
/// was cancelled it answers nothing.
pub struct HalfReply {
    id: u64,
    sensitive: bool,
    cancelled: Arc<AtomicBool>,
    /// `None` once answered.
    answer: Option<HalfAnswer>,
}

impl HalfReply {
    /// The reply of the call `id`. It answers nothing once `cancelled` is set.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn new(
        id: u64,
        sensitive: bool,
        cancelled: Arc<AtomicBool>,
        answer: HalfAnswer,
    ) -> HalfReply {
        HalfReply {
            id,
            sensitive,
            cancelled,
            answer: Some(answer),
        }
    }

    /// The id of the call.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Whether the call was cancelled. An answer is then ignored.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Answers the call. The message of a `PluginError::Plugin` can reach a log, so use a fixed
    /// sentence and never a payload. The host cuts it if it is long.
    pub fn send(mut self, result: Result<Vec<u8>, PluginError>) {
        let mut result = result;
        let Some(answer) = self.answer.take() else {
            return;
        };
        if self.is_cancelled() {
            if self.sensitive
                && let Ok(bytes) = &mut result
            {
                wipe(bytes);
            }
            return;
        }
        answer(self.id, result);
    }
}

impl Drop for HalfReply {
    fn drop(&mut self) {
        let Some(answer) = self.answer.take() else {
            return;
        };
        if self.is_cancelled() {
            return;
        }
        let message = if thread::panicking() {
            PANICKED
        } else {
            NO_REPLY
        };
        answer(
            self.id,
            Err(PluginError::Plugin {
                code: HALF_FAILED_CODE,
                message: message.to_owned(),
            }),
        );
    }
}

impl fmt::Debug for HalfReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HalfReply")
            .field("id", &self.id)
            .field("sensitive", &self.sensitive)
            .field("cancelled", &self.is_cancelled())
            .field("answered", &self.answer.is_none())
            .finish()
    }
}

/// The host's end of a half's events, called from any thread.
///
/// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
pub type HalfEmitter = Arc<dyn Fn(u32, Vec<u8>) + Send + Sync>;

/// Sends a platform half's events, from any thread.
#[derive(Clone)]
pub struct HalfEvents {
    emit: HalfEmitter,
}

impl HalfEvents {
    /// Events go to `emit`.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn new(emit: HalfEmitter) -> HalfEvents {
        HalfEvents { emit }
    }

    /// Sends an event. It is dropped when nobody listens, when it is over the channel's limit and
    /// after the host closed.
    pub fn emit(&self, event: u32, payload: Vec<u8>) {
        (self.emit)(event, payload);
    }
}

impl fmt::Debug for HalfEvents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HalfEvents").finish_non_exhaustive()
    }
}
