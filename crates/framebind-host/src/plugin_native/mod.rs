//! The platform end of the plugin channel: the queue of what Rust sends ([`Outgoing`]), which the
//! host's pump thread takes with `wait`, and the wire forms both sides agree on.
//!
//! The queue's lock is held only to push, pop or close, never while the bridge runs, so
//! [`QueueNative::send`] never waits on the pump and the UI thread never waits on a blocked
//! [`QueueNative::wait`].

use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::{NativeSide, Outgoing, PluginBridge, PluginError, Writer};
use zeroize::{Zeroize, Zeroizing};

/// Reply status codes shared with Kotlin (`nativePluginReply`'s `status`).
pub const REPLY_OK: i32 = 0;
pub const REPLY_UNKNOWN_METHOD: i32 = 1;
pub const REPLY_BAD_MESSAGE: i32 = 2;
pub const REPLY_PLUGIN_ERROR: i32 = 3;
pub const REPLY_MISSING: i32 = 4;
pub const REPLY_HOST_GONE: i32 = 5;
/// Kotlin refused a reply, or a call's payload, over the plugin's `maxMessage`.
pub const REPLY_TOO_LARGE: i32 = 6;
/// Kotlin refused a call as the queue in front of its plugin was full (`PluginExecutors.kt`).
/// Maps to [`PluginError::Busy`].
pub const REPLY_BUSY: i32 = 7;

/// The largest payload array JNI copies in. The bridge applies each channel's own limit; this
/// only refuses what no channel should take.
pub const MAX_JNI_PAYLOAD: usize = 64 << 20;

/// A call that finds this many messages waiting for the pump is not queued: it is answered
/// [`PluginError::Busy`] and its payload wiped. A cancel, listen or unlisten is always queued, as
/// dropping one would leave the native side out of step.
///
/// Equal to `MAX_QUEUED_CALLS` in `android/host/.../plugin/PluginExecutors.kt`, so a burst this
/// queue accepted fits one plugin's queue. A test on each side checks it.
pub const MAX_QUEUED: usize = 1024;

/// The most payload bytes the queued calls hold. A call is admitted when no payload bytes are
/// queued, whatever its size, or when its payload fits what is left; empty payloads are bounded by
/// [`MAX_QUEUED`] alone. A call that does not fit is answered [`PluginError::Busy`], its payload
/// wiped. A call's bytes are freed when the pump takes it, after [`close`](QueueNative::close)
/// too, and all at once on [`discard`](QueueNative::discard).
///
/// Equal to `MAX_QUEUED_BYTES` in `android/host/.../plugin/PluginExecutors.kt`, which has the same
/// rule. A test on each side checks it.
pub const MAX_QUEUED_BYTES: usize = 16 << 20;

/// The longest plugin error message kept, in chars.
pub const MAX_ERROR_MESSAGE_CHARS: usize = 256;

/// Wire kinds: the first byte of an encoded [`Outgoing`].
const KIND_CALL: u8 = 0;
const KIND_CANCEL: u8 = 1;
const KIND_LISTEN: u8 = 2;
const KIND_UNLISTEN: u8 = 3;
/// One byte, no body. Only `wait` makes it, for a value waiting for the UI thread.
const KIND_WAKE: u8 = 4;

/// The queue Kotlin's pump thread waits on.
///
/// It holds the app's bridge, so the bridge outlives the host while a JNI handle to this queue
/// lives: a late reply then finds no pending call and is dropped and wiped.
pub struct QueueNative {
    queue: Mutex<Queue>,
    /// Signalled when a message is queued, a wake is owed or the queue closes.
    ready: Condvar,
    bridge: PluginBridge,
    /// Pumps blocked in `wait`, for tests. Counted under the lock, so a test that sees the count
    /// and then takes the lock finds the pump inside the condvar's wait.
    #[cfg(test)]
    waiting: std::sync::atomic::AtomicUsize,
}

#[derive(Default)]
struct Queue {
    /// Oldest first. A sensitive `Call` wipes its payload on drop.
    messages: VecDeque<Outgoing>,
    /// The payload bytes of the queued calls.
    bytes: usize,
    /// `wait` returns the wake once nothing else is queued, and only that clears it: a message
    /// taken in `nativePluginWait`'s retry loop does not return to Kotlin, so it posts no delivery.
    wake: bool,
    closed: bool,
}

impl QueueNative {
    /// A queue for `bridge`'s messages. The caller sets it as the bridge's native side.
    pub fn new(bridge: PluginBridge) -> Arc<QueueNative> {
        Arc::new(QueueNative {
            queue: Mutex::default(),
            ready: Condvar::new(),
            bridge,
            #[cfg(test)]
            waiting: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    /// No user code runs under the lock, so a poisoned one is taken over.
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocks until a message is queued or a wake is owed, and returns the message's [`encode`]d
    /// bytes, oldest first, or the one-byte wake `[4]` once no message is left. After
    /// [`close`](QueueNative::close) it no longer blocks: it returns what `close` kept, then
    /// `None`.
    ///
    /// A sensitive call's payload is wiped here, and the returned bytes that hold it are wiped when
    /// they drop.
    pub fn wait(&self) -> Option<Zeroizing<Vec<u8>>> {
        loop {
            // `None` is the wake; its byte is made after the lock is released.
            let message = {
                let mut queue = self.lock();
                loop {
                    if let Some(message) = queue.messages.pop_front() {
                        queue.bytes -= payload_len(&message);
                        break Some(message);
                    }
                    if queue.closed {
                        return None;
                    }
                    if std::mem::take(&mut queue.wake) {
                        break None;
                    }
                    queue = self.block(queue);
                }
            };
            let Some(message) = message else {
                return Some(Zeroizing::new(vec![KIND_WAKE]));
            };
            let bytes = encode(&message);
            drop(message);
            // Empty only for a kind this host does not know, which Kotlin would not know either.
            if !bytes.is_empty() {
                return Some(bytes);
            }
        }
    }

    fn block<'a>(&'a self, queue: MutexGuard<'a, Queue>) -> MutexGuard<'a, Queue> {
        #[cfg(test)]
        self.waiting
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let queue = self
            .ready
            .wait(queue)
            .unwrap_or_else(PoisonError::into_inner);
        #[cfg(test)]
        self.waiting
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        queue
    }

    /// Pumps blocked in [`wait`](QueueNative::wait) now.
    #[cfg(test)]
    pub(crate) fn waiting_pumps(&self) -> usize {
        self.waiting.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Owes the pump one wake, for a value waiting for the UI thread; any thread. Wakes asked for
    /// before the pump takes one make one. A full queue does not refuse it, and after
    /// [`close`](QueueNative::close) it does nothing. It does no heap operation.
    pub fn wake(&self) {
        {
            let mut queue = self.lock();
            if queue.closed || queue.wake {
                return;
            }
            queue.wake = true;
        }
        self.ready.notify_one();
    }

    /// Closes the queue and wakes `wait`, which hands over the waiting calls in order and then
    /// returns `None`. The Android bridge runs none of them and zero-fills a sensitive payload. A
    /// call whose cancel waited behind it is dropped with that cancel. A cancel of a call the pump
    /// already took is kept; listens, unlistens and an owed wake are dropped.
    ///
    /// Then closes the bridge: its pending calls, the waiting ones too, end with `HostGone`, and a
    /// reply answers nothing. Later messages are dropped. It waits for no pump. Idempotent.
    /// [`discard`](QueueNative::discard) also drops the waiting calls.
    pub fn close(&self) {
        let dropped = {
            let mut queue = self.lock();
            queue.closed = true;
            queue.keep_unrun_calls()
        };
        self.ready.notify_all();
        drop(dropped);
        self.bridge.close();
    }

    /// For a host that ends, whose pump takes nothing any more: [`close`](QueueNative::close), but
    /// everything queued is dropped, sensitive calls wiped. `wait` returns `None` from now on.
    /// Idempotent.
    pub fn discard(&self) {
        let dropped = {
            let mut queue = self.lock();
            queue.closed = true;
            queue.bytes = 0;
            std::mem::take(&mut queue.messages)
        };
        self.ready.notify_all();
        drop(dropped);
        self.bridge.close();
    }

    /// The app's bridge, which replies and events from Kotlin go to, from any thread.
    pub fn bridge(&self) -> &PluginBridge {
        &self.bridge
    }
}

impl NativeSide for QueueNative {
    /// Queues `message` for the pump; after [`close`](QueueNative::close) drops it instead. A call
    /// past [`MAX_QUEUED`] or [`MAX_QUEUED_BYTES`] is answered [`PluginError::Busy`] through the
    /// bridge and its payload wiped.
    fn send(&self, mut message: Outgoing) {
        let mut queue = self.lock();
        if queue.closed {
            drop(queue);
            drop(message);
            return;
        }
        if let Outgoing::Call { id, payload, .. } = &mut message
            && !queue.admits(payload.len())
        {
            drop(queue);
            let id = *id;
            // Wiped whatever the channel: it goes nowhere.
            payload.zeroize();
            drop(message);
            self.bridge.reply(id, Err(PluginError::Busy));
            return;
        }
        queue.bytes += payload_len(&message);
        queue.messages.push_back(message);
        drop(queue);
        self.ready.notify_one();
    }
}

impl Queue {
    /// Keeps the calls not cancelled and the cancels of calls not here. Returns the rest, to drop
    /// after the lock is released.
    fn keep_unrun_calls(&mut self) -> Vec<Outgoing> {
        let mut calls = HashSet::new();
        let mut cancels = HashSet::new();
        for message in &self.messages {
            match message {
                Outgoing::Call { id, .. } => calls.insert(*id),
                Outgoing::Cancel { id, .. } => cancels.insert(*id),
                _ => false,
            };
        }
        let (kept, dropped): (Vec<_>, Vec<_>) = std::mem::take(&mut self.messages)
            .into_iter()
            .partition(|message| match message {
                Outgoing::Call { id, .. } => !cancels.contains(id),
                Outgoing::Cancel { id, .. } => !calls.contains(id),
                _ => false,
            });
        self.bytes = kept.iter().map(payload_len).sum();
        self.messages = kept.into();
        dropped
    }

    fn admits(&self, len: usize) -> bool {
        admits(self.messages.len(), self.bytes, len)
    }
}

/// Whether a queue with `queued` entries and `queued_bytes` payload bytes may take a call of
/// `len` bytes: the rule of [`MAX_QUEUED_BYTES`], the same as Kotlin's `QueuedBytes.tryAdmit`.
/// The platform halves' queues (`plugin_halves`) use it too.
pub(crate) fn admits(queued: usize, queued_bytes: usize, len: usize) -> bool {
    queued < MAX_QUEUED
        && (len == 0 || queued_bytes == 0 || queued_bytes.saturating_add(len) <= MAX_QUEUED_BYTES)
}

/// What `message` counts against [`MAX_QUEUED_BYTES`].
fn payload_len(message: &Outgoing) -> usize {
    match message {
        Outgoing::Call { payload, .. } => payload.len(),
        _ => 0,
    }
}

/// Counts only: a payload is never printed.
impl fmt::Debug for QueueNative {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let queue = self.lock();
        f.debug_struct("QueueNative")
            .field("queued", &queue.messages.len())
            .field("queued_bytes", &queue.bytes)
            .field("closed", &queue.closed)
            .finish_non_exhaustive()
    }
}

/// The wire form of `message`, in core's plugin codec. A `u8` kind, then:
///
/// - 0, call: `u64` id, `str` channel, `u32` method, `bool` sensitive, `bytes` payload
/// - 1, cancel: `u64` id, `str` channel
/// - 2, listen, and 3, unlisten: `str` channel
///
/// Kind 4, the wake, is made only by `wait`. A sensitive call is built in a sensitive [`Writer`],
/// so buffer growth leaves no copy of the payload, and the returned bytes are wiped on drop. A
/// kind this host does not know (`Outgoing` may grow) encodes as empty.
pub fn encode(message: &Outgoing) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(match message {
        Outgoing::Call {
            id,
            channel,
            method,
            sensitive,
            payload,
        } => {
            let mut w = if *sensitive {
                Writer::sensitive()
            } else {
                Writer::new()
            };
            w.u8(KIND_CALL)
                .u64(*id)
                .str(channel)
                .u32(*method)
                .bool(*sensitive)
                .bytes(payload);
            w.finish()
        }
        Outgoing::Cancel { id, channel } => {
            let mut w = Writer::new();
            w.u8(KIND_CANCEL).u64(*id).str(channel);
            w.finish()
        }
        Outgoing::Listen { channel } => {
            let mut w = Writer::new();
            w.u8(KIND_LISTEN).str(channel);
            w.finish()
        }
        Outgoing::Unlisten { channel } => {
            let mut w = Writer::new();
            w.u8(KIND_UNLISTEN).str(channel);
            w.finish()
        }
        _ => Vec::new(),
    })
}

/// The call id of an encoded `Call`, or `None` for any other message.
pub fn call_id(encoded: &[u8]) -> Option<u64> {
    let mut r = framebind_core::plugin::Reader::new(encoded);
    if r.u8().ok()? != KIND_CALL {
        return None;
    }
    r.u64().ok()
}

/// The result of a reply from Kotlin. `status` is a `REPLY_*` code, and any other is
/// `BadMessage`. `code` and `message` are a plugin error's, the message cut to
/// [`MAX_ERROR_MESSAGE_CHARS`] chars.
///
/// A payload that comes with a failure is wiped, as the channel may be sensitive.
pub fn reply_result(
    status: i32,
    code: i32,
    message: Option<String>,
    payload: Option<Vec<u8>>,
) -> Result<Vec<u8>, PluginError> {
    let mut payload = payload;
    let error = match status {
        REPLY_OK => return Ok(payload.take().unwrap_or_default()),
        REPLY_UNKNOWN_METHOD => PluginError::UnknownMethod,
        REPLY_PLUGIN_ERROR => PluginError::Plugin {
            code,
            message: cut(message.unwrap_or_default()),
        },
        REPLY_MISSING => PluginError::Missing,
        REPLY_HOST_GONE => PluginError::HostGone,
        REPLY_TOO_LARGE => PluginError::TooLarge,
        REPLY_BUSY => PluginError::Busy,
        REPLY_BAD_MESSAGE => PluginError::BadMessage,
        _ => PluginError::BadMessage,
    };
    if let Some(payload) = &mut payload {
        payload.zeroize();
    }
    Err(error)
}

/// `message` cut to [`MAX_ERROR_MESSAGE_CHARS`] chars.
pub(crate) fn cut(mut message: String) -> String {
    if let Some((at, _)) = message.char_indices().nth(MAX_ERROR_MESSAGE_CHARS) {
        message.truncate(at);
    }
    message
}

#[cfg(test)]
mod tests;
