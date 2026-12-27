//! A plugin's platform half written in Rust: the other end of its channel, which a host runs
//! on threads of its own, in place of a Kotlin or Swift half.
//!
//! Core holds the trait and the values a host hands a half; the threads, the routing and the
//! checks of each message are the host's (`framebind-host`'s `plugin_halves`). A plugin crate
//! implements [`PlatformHalf`] with core alone (a plugin crate uses core only), and an app
//! registers it on its `AppConfig`.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use zeroize::Zeroizing;

use super::bridge::{PluginError, wipe};
use super::channel::Channel;

/// The most calls one platform half runs at once: [`PlatformHalf::concurrency`] is 1 to this. A
/// host refuses a half that asks for more, or for 0, when it starts. Its Kotlin twin is
/// `MAX_CONCURRENCY` of the HTTPS plugin's Kotlin half, which allows the same 1 to 8.
pub const MAX_HALF_THREADS: usize = 8;

/// The plugin error code a host answers for a platform half that failed: its `call` panicked,
/// or it dropped a call's [`HalfReply`] unanswered. The Kotlin bridge answers the same code for
/// an `onCall` that threw (`plugins/https/wire-vectors.txt`, "Code -1").
pub const HALF_FAILED_CODE: i32 = -1;

/// The message of a [`HALF_FAILED_CODE`] answer whose call's thread was unwinding.
const PANICKED: &str = "panicked";

/// The message of a [`HALF_FAILED_CODE`] answer whose reply handle was dropped unanswered.
const NO_REPLY: &str = "no reply";

/// A plugin's platform half written in Rust: the other end of its channel, run by the host on
/// threads of its own. Its Kotlin twin is the interface `dev.framebind.host.plugin.Plugin`.
///
/// `channel` and `concurrency` are read once each, on the UI thread, when the host starts; a panic
/// in either is caught and refuses the half. No other method runs on the UI thread: `call` runs on
/// one of the half's `framebind-plugin` threads, and `cancel`, `listen`, `unlisten`, `unrun` and
/// `close` on the host's `framebind-plugin-control` thread. A panic in any of them is caught; one
/// in `call` answers the call [`HALF_FAILED_CODE`].
///
/// The host keeps the half in an `Arc`, which its threads share: the half drops on whichever
/// thread lets go of it last, the UI thread among them (when the host drops with no call
/// running). Keep its `Drop` short, and free of panics.
pub trait PlatformHalf: Send + Sync + 'static {
    /// The channel it answers: the same `Channel` value the plugin's Rust half declares (its
    /// name, its flag and its message limit). Read once, on the UI thread, when the host
    /// starts. The host
    /// refuses a message whose payload is over this channel's limit or whose flag differs.
    fn channel(&self) -> Channel;

    /// How many of its calls run at once, 1 to [`MAX_HALF_THREADS`]; read once, on the UI thread,
    /// when the host starts. At 1 its calls run one at a time in arrival order; above 1 no order is
    /// promised.
    fn concurrency(&self) -> usize {
        1
    }

    /// One call, on one of this half's `framebind-plugin` threads. It may block, or keep the
    /// call's [`HalfReply`] ([`HalfCall::into_reply`]) and answer later from any thread.
    fn call(&self, call: HalfCall);

    /// On the host's `framebind-plugin-control` thread: call `id`, which `call` received, was
    /// cancelled. Stop its work if it can; its reply is dropped. Returns promptly.
    fn cancel(&self, id: u64) {
        let _ = id;
    }

    /// On `framebind-plugin-control`: the first listener arrived; `events` sends from any
    /// thread.
    fn listen(&self, events: HalfEvents) {
        drop(events);
    }

    /// On `framebind-plugin-control`: the last listener left; later events are dropped.
    fn unlisten(&self) {}

    /// On `framebind-plugin-control`, after the host closed and before [`close`](Self::close):
    /// `call` waited for a thread and never runs. The host hands over each such call of the half
    /// once, in the order they came, so at most as many as its queue holds. By default it is
    /// dropped, and so is what the app asked for.
    ///
    /// A half that has to do something all the same, as one that takes text off the screen, notes
    /// it here and does it at its `close`. It returns at once: the time that a host gives the
    /// closes runs meanwhile. The app has its answer (`HostGone`), so a reply answers nothing.
    fn unrun(&self, call: HalfCall) {
        drop(call);
    }

    /// On `framebind-plugin-control`, once, after the host closed: stop every piece of work of
    /// its own. Calls still pending were answered `HostGone`; later replies are dropped.
    ///
    /// A half that shows something outside the app's window takes it away before this returns. On
    /// Windows, Linux and the Mac the process ends soon after, and the host waits for this call:
    /// at most 500 ms for all the app's halves together, on their one thread, in the order the app
    /// registered them, so a slow `close` uses up the time of the ones behind it. Android, the
    /// iPhone and Mac Catalyst wait for nothing.
    fn close(&self) {}
}

/// One call to a platform half. A sensitive call's payload is wiped when the `HalfCall` drops,
/// when it answers ([`HalfCall::reply`]) and when it hands its reply on
/// ([`HalfCall::into_reply`]). `Debug` shows the id, the method and the flag, and the length
/// only when the call is not sensitive.
///
/// Dropped unanswered, its [`HalfReply`] answers [`HALF_FAILED_CODE`].
pub struct HalfCall {
    id: u64,
    method: u32,
    /// Declared before `reply`, so a dropped call wipes its payload before its reply answers.
    payload: CallBytes,
    reply: HalfReply,
}

/// A call's payload: wiped when it drops, when sensitive.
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
    /// For hosts: call `id` of `method` with `payload`, on a channel that is `sensitive` or
    /// not, answered through `reply`.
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

    /// The call's id, which a later [`PlatformHalf::cancel`] names.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The method number, as the plugin defines it.
    pub fn method(&self) -> u32 {
        self.method
    }

    /// The channel's flag, which equals the half's own: the host refuses a call whose flag
    /// differs from the half's channel.
    pub fn is_sensitive(&self) -> bool {
        self.payload.sensitive
    }

    /// The encoded arguments ([`codec`](crate::plugin::codec)).
    pub fn payload(&self) -> &[u8] {
        &self.payload.bytes
    }

    /// The bytes, out of the call, in the same buffer, as
    /// [`Payload::into_vec`](crate::plugin::Payload::into_vec): they are wiped when the returned
    /// value drops, on every channel, and a copy made from them is the half's to wipe. The call
    /// has an empty payload from then on.
    pub fn take_payload(&mut self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(std::mem::take(&mut self.payload.bytes))
    }

    /// Whether the call was cancelled: its reply is no longer wanted.
    pub fn is_cancelled(&self) -> bool {
        self.reply.is_cancelled()
    }

    /// Answers now; the payload is wiped as the call drops.
    pub fn reply(self, result: Result<Vec<u8>, PluginError>) {
        let HalfCall { payload, reply, .. } = self;
        drop(payload);
        reply.send(result);
    }

    /// The reply handle, to answer later from any thread; the payload is wiped here.
    pub fn into_reply(self) -> HalfReply {
        let HalfCall { payload, reply, .. } = self;
        drop(payload);
        reply
    }
}

impl fmt::Debug for HalfCall {
    /// Never the bytes; the length only of a call that is not sensitive.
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

/// The host's end of one answer: called at most once per call, from any thread, never with a
/// lock of the half's held by the framework.
///
/// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
pub type HalfAnswer = Arc<dyn Fn(u64, Result<Vec<u8>, PluginError>) + Send + Sync>;

/// Answers one call once, from any thread. `Send`, not `Clone`.
///
/// Dropped unanswered, it answers `PluginError::Plugin` with the code [`HALF_FAILED_CODE`]
/// and a fixed message: "panicked" while its thread unwinds, else "no reply". A cancelled
/// call's handle answers nothing, whether sent or dropped, and wipes what it was sent when the
/// call is sensitive.
pub struct HalfReply {
    id: u64,
    sensitive: bool,
    cancelled: Arc<AtomicBool>,
    /// `None` once answered.
    answer: Option<HalfAnswer>,
}

impl HalfReply {
    /// For hosts: the reply of call `id`, on a channel that is `sensitive` or not, which
    /// answers nothing once `cancelled` is set and otherwise calls `answer` once.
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

    /// The id of the call it answers.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Whether the call was cancelled: a [`send`](HalfReply::send) now answers nothing.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Answers the call with `result`. A `PluginError::Plugin` message is a fixed sentence,
    /// never a payload (it may reach a log); the host cuts it to its longest kept message.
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
    /// Answers [`HALF_FAILED_CODE`] for a call left unanswered and not cancelled.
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

/// The host's end of a half's events: called from any thread.
///
/// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
pub type HalfEmitter = Arc<dyn Fn(u32, Vec<u8>) + Send + Sync>;

/// Sends a platform half's events, from any thread. `Clone`, `Send`, `Sync`.
#[derive(Clone)]
pub struct HalfEvents {
    emit: HalfEmitter,
}

impl HalfEvents {
    /// For hosts: events go to `emit`.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn new(emit: HalfEmitter) -> HalfEvents {
        HalfEvents { emit }
    }

    /// Sends event `event` with `payload`. It is dropped (and wiped) when it is over the
    /// channel's limit, when nobody listens, and once the host closed.
    pub fn emit(&self, event: u32, payload: Vec<u8>) {
        (self.emit)(event, payload);
    }
}

impl fmt::Debug for HalfEvents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HalfEvents").finish_non_exhaustive()
    }
}
