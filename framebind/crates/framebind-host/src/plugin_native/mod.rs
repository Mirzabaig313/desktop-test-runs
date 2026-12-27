//! The platform end of the plugin channel: a queue of what Rust sends ([`Outgoing`]), which
//! the host's one pump thread takes with `wait`, and the wire forms both sides agree on.
//! Besides the messages, the queue owes at most one wake ([`QueueNative::wake`]): a one-byte
//! message (kind 4) that `wait` returns once nothing else is queued, so the pump returns and
//! the platform side posts the delivery that runs the values waiting for the UI thread.
//!
//! The queue, its encoding and the reply mapping are plain Rust, tested on the build machine;
//! a platform host crate wraps them in its own calls.
//!
//! Lock discipline: the queue's `Mutex` is held only to push, pop or close, never while the
//! bridge runs, so [`QueueNative::send`] (called by the bridge from any thread) never waits
//! on the pump, and [`QueueNative::wait`] never holds anything the UI thread needs while it
//! blocks.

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
/// Kotlin refused a reply over the plugin's `maxMessage`, or a call whose payload was over it.
pub const REPLY_TOO_LARGE: i32 = 6;
/// Kotlin refused a call because a queue in front of its plugin was full
/// (`PluginExecutors.kt`: `MAX_QUEUED_CALLS`, `MAX_QUEUED_BYTES`); maps to
/// [`PluginError::Busy`], as a call this queue refuses does.
pub const REPLY_BUSY: i32 = 7;

/// The largest payload array JNI copies in. Which channel a reply or event is for, and so its
/// limit, is not known until the bridge looks, so JNI refuses only what no channel should
/// take; the bridge then applies the channel's own limit.
pub const MAX_JNI_PAYLOAD: usize = 64 << 20;

/// The most messages the queue holds while the pump has not taken them. A call past it is not
/// queued but answered [`PluginError::Busy`] (its payload wiped); a cancel, listen or unlisten
/// is always queued: each is a few bytes, and dropping one would leave the native side out of
/// step.
///
/// Its Kotlin twin is `MAX_QUEUED_CALLS` in `android/host/.../plugin/PluginExecutors.kt`, the
/// bound of each background plugin's queue and of a main-thread plugin's posted calls, so a
/// burst this queue accepted fits one plugin's queue. A test in each language reads the other's
/// source and checks the two are equal.
pub const MAX_QUEUED: usize = 1024;

/// The most payload bytes the queued calls hold: 16 MiB. A call is admitted while no payload
/// bytes are queued, whatever its size, or when its payload fits what is left; an empty
/// payload counts 0 bytes and is bounded by [`MAX_QUEUED`] alone. A call that does not fit is
/// answered [`PluginError::Busy`], its payload wiped. The bytes leave the budget when the
/// pump takes the call, after [`close`](QueueNative::close) too, and all at once at
/// [`discard`](QueueNative::discard).
///
/// Its Kotlin twin, with the same admission rule, is `MAX_QUEUED_BYTES` in
/// `android/host/.../plugin/PluginExecutors.kt`; a test in each language checks the two are
/// equal.
pub const MAX_QUEUED_BYTES: usize = 16 << 20;

/// The longest plugin error message kept, in chars; the rest is cut.
pub const MAX_ERROR_MESSAGE_CHARS: usize = 256;

/// Wire kinds: the first byte of an encoded [`Outgoing`].
const KIND_CALL: u8 = 0;
const KIND_CANCEL: u8 = 1;
const KIND_LISTEN: u8 = 2;
const KIND_UNLISTEN: u8 = 3;
/// The wake: one byte, no body; only `wait` makes it, for a value waiting for the UI thread.
const KIND_WAKE: u8 = 4;

/// The queue Kotlin's pump thread waits on. Not Android-only: its tests run on the host.
///
/// It holds the app's bridge, so the bridge outlives the host while a JNI handle to this
/// queue lives: a late reply then finds no pending call and is dropped (and wiped).
pub struct QueueNative {
    queue: Mutex<Queue>,
    /// Wakes the pump: a message was queued, a wake is owed, or the queue closed.
    ready: Condvar,
    bridge: PluginBridge,
    /// Pumps blocked in `wait` on `ready` now, for tests that must send only once the pump
    /// waits (guideline 67): counted under the queue's lock, so a test that sees it and then
    /// takes the lock finds the pump inside the condvar's wait.
    #[cfg(test)]
    waiting: std::sync::atomic::AtomicUsize,
}

#[derive(Default)]
struct Queue {
    /// Oldest first. A sensitive `Call` wipes its payload when it drops.
    messages: VecDeque<Outgoing>,
    /// The payload bytes of the queued calls, at most [`MAX_QUEUED_BYTES`] (see its rule).
    bytes: usize,
    /// A wake is owed: `wait` returns it once nothing else is queued. Only returning it clears
    /// it, since `nativePluginWait`'s retry loop may take a message without returning to
    /// Kotlin, and a message taken there posts no delivery.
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

    /// The queue. Never poisoned in practice (no user code runs under the lock); a poisoned
    /// lock is taken over rather than spreading the panic.
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocks until a message is queued or a wake is owed. Once closed it blocks no more: it
    /// returns what [`close`](QueueNative::close) kept, then `None`. The bytes are
    /// `encode(message)`, oldest first, then the one-byte wake `[4]` once nothing else is
    /// queued (taking a message leaves the wake owed).
    ///
    /// For a sensitive call the bytes hold the payload: they are wiped when the returned value
    /// drops. The message itself (and its payload) is wiped here.
    pub fn wait(&self) -> Option<Zeroizing<Vec<u8>>> {
        loop {
            // `None`: the wake, taken under the lock; its one byte is made after letting go.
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
            // A sensitive call's payload is wiped as the message drops.
            drop(message);
            // Empty only for a kind this host does not know: Kotlin would not know it either.
            if !bytes.is_empty() {
                return Some(bytes);
            }
        }
    }

    /// Waits on `ready`, letting go of the queue's lock meanwhile.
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

    /// Owes the pump one wake, for a value waiting for the UI thread; any thread. Wakes asked
    /// for before the pump takes one make one. Never refused for a full queue (the wake takes
    /// no room); after [`close`](QueueNative::close) it does nothing. No heap operation:
    /// it holds the queue's lock only to set a flag.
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

    /// Closes the queue and wakes `wait`, which hands over each call that waited, in the order
    /// they came, and then returns `None`: at most as many as the queue holds. The Android bridge
    /// runs none of them, and zero-fills a sensitive payload. A call whose cancel waited behind it
    /// goes with it. A cancel of a call the pump took before is kept, and a listen, an unlisten and an
    /// owed wake are dropped.
    ///
    /// Then closes the bridge: its pending calls end with `HostGone`, those that waited too, and a
    /// reply answers nothing. Later messages are dropped as they come. It waits for no pump.
    /// Idempotent. [`discard`](QueueNative::discard) drops what no pump took.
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

    /// [`close`](QueueNative::close), and drops what is queued (each sensitive call wiped): for a
    /// host that ends, whose pump has ended or takes nothing any more. `wait` returns `None` from
    /// now on. Idempotent.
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

    /// The app's bridge, which replies and events from Kotlin go to (from any thread).
    pub fn bridge(&self) -> &PluginBridge {
        &self.bridge
    }
}

impl NativeSide for QueueNative {
    /// Queues `message` for the pump; after [`close`](QueueNative::close) it is dropped
    /// (wiped, if a sensitive call) instead. A call that finds [`MAX_QUEUED`] messages waiting,
    /// or whose payload does not fit [`MAX_QUEUED_BYTES`], is answered
    /// [`PluginError::Busy`] through the bridge instead, its payload wiped.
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
    /// Keeps the calls that were not cancelled, and the cancels of calls that are not here. Returns
    /// the rest, for the caller to drop once it let go of the lock.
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

    /// Whether a call with `len` payload bytes may be queued ([`admits`]).
    fn admits(&self, len: usize) -> bool {
        admits(self.messages.len(), self.bytes, len)
    }
}

/// Whether a queue holding `queued` calls with `queued_bytes` payload bytes may take one more
/// with `len` bytes: under [`MAX_QUEUED`] calls, and its bytes fit [`MAX_QUEUED_BYTES`] (always
/// when none are queued, or `len` is 0). The same rule as Kotlin's `QueuedBytes.tryAdmit`;
/// this queue and each platform half's queue (`plugin_halves`) apply it.
pub(crate) fn admits(queued: usize, queued_bytes: usize, len: usize) -> bool {
    queued < MAX_QUEUED
        && (len == 0 || queued_bytes == 0 || queued_bytes.saturating_add(len) <= MAX_QUEUED_BYTES)
}

/// The payload bytes `message` counts against [`MAX_QUEUED_BYTES`]: a call's payload, 0 for
/// anything else.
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

/// Wire form of an `Outgoing`, with core's plugin codec:
/// u8 kind (0 call, 1 cancel, 2 listen, 3 unlisten), then
/// call: u64 id, str channel, u32 method, bool sensitive, bytes payload;
/// cancel: u64 id, str channel;  listen / unlisten: str channel.
/// Kind 4 is the wake: one byte, no body; only `wait` makes it, for a value waiting for the
/// UI thread, never this function.
///
/// A sensitive call is built in a sensitive [`Writer`], so no copy left behind as the buffer
/// grows holds its payload; the bytes returned are wiped when they drop. A kind this host does
/// not know (`Outgoing` may grow) encodes as nothing.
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

/// Any other status is `BadMessage`. `message` is cut to 256 chars.
///
/// A payload that comes with a failure is wiped: it is not passed on, and the channel may be
/// sensitive.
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

/// `message` cut to [`MAX_ERROR_MESSAGE_CHARS`] chars: a Kotlin half's message here, and a
/// Rust platform half's in `plugin_halves`.
pub(crate) fn cut(mut message: String) -> String {
    if let Some((at, _)) = message.char_indices().nth(MAX_ERROR_MESSAGE_CHARS) {
        message.truncate(at);
    }
    message
}

#[cfg(test)]
mod tests;
