//! The thread-safe core of the plugin channel: the table of pending calls, the UI thread's
//! inbox of replies and events, and the native side they go to.
//!
//! Lock discipline: the one `Mutex` is never held while a [`NativeSide`] runs or while user
//! code runs (no user code runs here at all; the UI thread's callbacks live in
//! [`PluginUi`](super::channel::PluginUi)). Every method decides under the lock, takes what it
//! needs out (an `Arc` of the native side, the message), lets go, and only then calls out. So a
//! native side may answer from inside `send` (as `TestNative::answer` does), on any thread.
//!
//! Native input is hostile: a reply or event for an id or channel this side does not know is
//! dropped, and its payload wiped, whatever the channel.

mod blocking;

use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, ThreadId};

use zeroize::Zeroize;

use super::channel::Channel;
use super::payload::Payload;

/// The most events the UI thread's inbox holds. Past it the oldest is dropped and wiped, and
/// the next delivery raises one `PluginEventsDropped` warning with the count.
pub const MAX_PENDING_EVENTS: usize = 1024;

/// The most UI calls held while no native side has been set yet (see
/// [`PluginBridge::set_native`]). Past it a new call is answered `Missing` at the next delivery
/// instead of held.
pub const MAX_HELD_CALLS: usize = 256;

/// The most calls one bridge has sent to its native side and not had answered, cancelled or
/// timed out, UI and blocking calls together. Past it a new call is refused with
/// [`PluginError::Busy`] and never sent: a UI call's callback gets it at the next delivery, a
/// blocking call returns it at once (a sensitive payload is wiped either way). It sits above
/// the queue bounds hosts keep in front of their plugins (1,024 calls in `framebind-android`),
/// so a host's own refusal comes first while its queue is stalled; this bound covers the
/// calls a native side has taken and not answered. A native side that never answers keeps its
/// calls pending until the app lets go of them: a UI call leaves when it is cancelled
/// ([`CallHandle::cancel`](crate::plugin::CallHandle::cancel)) or its owner scope is disposed,
/// a blocking call when it times out or its token is cancelled. Until then new calls get
/// `Busy`, by design.
pub const MAX_PENDING_CALLS: usize = 4096;

/// The message limit a [`Channel`] starts with: 1 MiB.
pub(crate) const DEFAULT_MAX_MESSAGE: usize = 1 << 20;

/// Why a plugin call failed. `Debug` prints the length of a plugin's message, never its text.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PluginError {
    /// No native side is registered under the channel's name.
    Missing,
    /// The native side does not know the method.
    UnknownMethod,
    /// A message could not be decoded.
    BadMessage,
    /// The message is over the channel's limit.
    TooLarge,
    /// The plugin's own failure: its code and a short message, both sent by the native side
    /// as their own fields of the reply (on Android the exception's class name), never taken
    /// from a payload.
    Plugin {
        /// The plugin's error code.
        code: i32,
        /// A short description from the native side; never a payload.
        message: String,
    },
    /// A blocking call made with a `CancelToken` that was cancelled.
    Cancelled,
    /// A blocking call's timeout passed first.
    TimedOut,
    /// The host went away with the call pending, or before it could be sent: the bridge
    /// closed, or its native side was replaced or failed while sending it.
    HostGone,
    /// A queue on the way to the plugin was full, so the call was refused and never reached
    /// it: [`MAX_PENDING_CALLS`] on this bridge, or a bound of the host's own queues (each
    /// host crate documents its bounds). The host is still there: a later call may go
    /// through.
    Busy,
}

impl fmt::Debug for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            PluginError::Plugin { code, message } => {
                return f
                    .debug_struct("Plugin")
                    .field("code", code)
                    .field("message_len", &message.len())
                    .finish();
            }
            PluginError::Missing => "Missing",
            PluginError::UnknownMethod => "UnknownMethod",
            PluginError::BadMessage => "BadMessage",
            PluginError::TooLarge => "TooLarge",
            PluginError::Cancelled => "Cancelled",
            PluginError::TimedOut => "TimedOut",
            PluginError::HostGone => "HostGone",
            PluginError::Busy => "Busy",
        };
        f.write_str(name)
    }
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PluginError::Missing => f.write_str("no native side for the plugin channel"),
            PluginError::UnknownMethod => f.write_str("the plugin does not know the method"),
            PluginError::BadMessage => f.write_str("a plugin message could not be decoded"),
            PluginError::TooLarge => f.write_str("a plugin message is over the channel's limit"),
            PluginError::Plugin { code, .. } => write!(f, "the plugin failed with code {code}"),
            PluginError::Cancelled => f.write_str("the plugin call was cancelled"),
            PluginError::TimedOut => f.write_str("the plugin call timed out"),
            PluginError::HostGone => f.write_str("the plugin host went away"),
            PluginError::Busy => f.write_str("the plugin's queue is full"),
        }
    }
}

impl std::error::Error for PluginError {}

/// What Rust sends to the native side. `Debug` never prints a payload, and prints a call's
/// payload length only when the call is not sensitive.
///
/// A sensitive `Call`'s payload is wiped when the message drops: a native side that keeps the
/// bytes takes them out (`std::mem::take`) and wipes its copy itself.
#[derive(PartialEq, Eq)]
#[non_exhaustive]
pub enum Outgoing {
    /// Call `method` with `payload`; the native side answers with one reply for `id`.
    Call {
        /// Names the call in its reply and in a later `Cancel`.
        id: u64,
        /// The channel's name.
        channel: &'static str,
        /// The method number, as the plugin defines it.
        method: u32,
        /// Whether the channel is sensitive: `payload` is wiped when this message drops, and a
        /// native side that keeps a copy wipes it.
        sensitive: bool,
        /// The encoded arguments ([`codec`](crate::plugin::codec)).
        payload: Vec<u8>,
    },
    /// Stop the call `id` if it is still running; its reply is no longer wanted.
    Cancel {
        /// The call to cancel.
        id: u64,
        /// The channel's name.
        channel: &'static str,
    },
    /// The first listener on the channel arrived: start sending its events.
    Listen {
        /// The channel's name.
        channel: &'static str,
    },
    /// The last listener on the channel left: stop sending its events.
    Unlisten {
        /// The channel's name.
        channel: &'static str,
    },
}

impl fmt::Debug for Outgoing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Outgoing::Call {
                id,
                channel,
                method,
                sensitive,
                payload,
            } => {
                let mut s = f.debug_struct("Call");
                s.field("id", id)
                    .field("channel", channel)
                    .field("method", method)
                    .field("sensitive", sensitive);
                // A sensitive call's length is left out too.
                if *sensitive {
                    return s.finish_non_exhaustive();
                }
                s.field("len", &payload.len()).finish()
            }
            Outgoing::Cancel { id, channel } => f
                .debug_struct("Cancel")
                .field("id", id)
                .field("channel", channel)
                .finish(),
            Outgoing::Listen { channel } => {
                f.debug_struct("Listen").field("channel", channel).finish()
            }
            Outgoing::Unlisten { channel } => f
                .debug_struct("Unlisten")
                .field("channel", channel)
                .finish(),
        }
    }
}

impl Drop for Outgoing {
    fn drop(&mut self) {
        if let Outgoing::Call {
            sensitive: true,
            payload,
            ..
        } = self
        {
            wipe(payload);
        }
    }
}

/// The native end of every channel. The Android host forwards to Kotlin; tests use `TestNative`.
///
/// `send` is called on whichever thread made the call (the UI thread, or a blocking caller's),
/// never with the bridge's lock held, so it may call [`PluginBridge::reply`] at once.
///
/// Because it is called outside the lock, a message may still arrive after
/// [`PluginBridge::close`] (or after the bridge moved on to another native side) from a caller
/// that was already on its way: an implementation ignores messages once its host is gone, and
/// a sensitive `Call`'s payload is wiped as the message drops.
pub trait NativeSide: Send + Sync {
    /// Takes one message. Should a `Call`'s `send` panic, the bridge ends that call before the
    /// panic goes on to the caller: a UI call's callback gets `HostGone` at the next delivery,
    /// and a blocking call's entry is removed (its thread is the one unwinding). A panic while
    /// [`PluginBridge::set_native`] sends the held calls also ends the ones not sent yet with
    /// `HostGone`.
    fn send(&self, message: Outgoing);
}

/// The Rust half of the plugin channel; the Kotlin half is `PluginBridge` in
/// `dev.framebind.host.plugin`, its twin. Thread-safe. One per `App`; `Clone` shares it.
#[derive(Clone)]
pub struct PluginBridge {
    shared: Arc<Shared>,
}

impl fmt::Debug for PluginBridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PluginBridge").finish_non_exhaustive()
    }
}

/// A [`PluginBridge`] that does not keep it alive (for a native side the bridge holds).
pub(crate) struct WeakBridge(Weak<Shared>);

impl WeakBridge {
    pub(crate) fn upgrade(&self) -> Option<PluginBridge> {
        self.0.upgrade().map(|shared| PluginBridge { shared })
    }
}

struct Shared {
    state: Mutex<State>,
    /// Wakes blocking callers: a reply filled their slot, or the bridge closed.
    answered: Condvar,
    /// The thread the bridge was made on: the UI thread, where a blocking call would wait on
    /// itself.
    ui_thread: ThreadId,
    /// Blocking callers waiting on `answered` now, for tests that must know a caller parked.
    #[cfg(test)]
    parked: std::sync::atomic::AtomicUsize,
}

#[derive(Default)]
struct State {
    native: Option<Arc<dyn NativeSide>>,
    /// A native side was set once: from then on nothing is held.
    had_native: bool,
    closed: bool,
    /// UI calls made before any native side was set (the root view's), in call order; at most
    /// [`MAX_HELD_CALLS`]. Not in `pending` until sent, so no reply can match them before.
    held: VecDeque<Held>,
    /// The last call id handed out; ids start at 1 and only grow.
    last_id: u64,
    pending: HashMap<u64, Pending>,
    /// Replies for UI callbacks, in arrival order.
    replies: VecDeque<Reply>,
    /// Events for UI listeners, in arrival order; at most [`MAX_PENDING_EVENTS`].
    events: VecDeque<Event>,
    /// Events dropped from a full inbox since the last delivery.
    dropped_events: u64,
    /// The stamp the next event gets: a listener hears only events stamped from the moment
    /// it started listening.
    next_event: u64,
    /// The channels the UI thread listens on.
    listening: HashMap<&'static str, Listening>,
}

struct Pending {
    channel: &'static str,
    sensitive: bool,
    max_message: usize,
    waiter: Waiter,
    /// The number of the `CancelToken` a blocking call was made with.
    token: Option<u64>,
    /// The token was cancelled while the call waited: its slot holds `Cancelled`, and its
    /// caller, on taking it, sends the native side the `Cancel` it owes.
    cancel_owed: bool,
}

enum Waiter {
    /// A callback on the UI thread: the reply goes to the inbox.
    Ui,
    /// A parked thread: the reply goes here, and the thread takes it.
    Blocking(Option<Result<Payload, PluginError>>),
}

/// A UI call waiting for the first native side. A sensitive payload is wiped when it drops
/// unsent.
struct Held {
    id: u64,
    channel: &'static str,
    method: u32,
    sensitive: bool,
    max_message: usize,
    payload: Vec<u8>,
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.sensitive {
            wipe(&mut self.payload);
        }
    }
}

#[derive(Clone, Copy)]
struct Listening {
    max_message: usize,
}

/// A reply waiting for the UI thread. A sensitive payload wipes itself when it drops.
pub(crate) struct Reply {
    pub(crate) id: u64,
    pub(crate) result: Result<Payload, PluginError>,
}

/// An event waiting for the UI thread, wiped when it drops on every channel: a Listen carries no
/// flag, so nothing would show that the two halves disagree about secrets.
pub(crate) struct Event {
    pub(crate) channel: &'static str,
    /// When it arrived (see `State::next_event`).
    pub(crate) stamp: u64,
    pub(crate) event: u32,
    pub(crate) payload: Vec<u8>,
}

impl Drop for Event {
    fn drop(&mut self) {
        wipe(&mut self.payload);
    }
}

/// What the UI thread takes from the bridge in one delivery.
pub(crate) struct Inbox {
    pub(crate) replies: VecDeque<Reply>,
    pub(crate) events: VecDeque<Event>,
    pub(crate) dropped_events: u64,
}

impl PluginBridge {
    /// A bridge whose UI thread is the calling thread.
    pub(crate) fn new() -> PluginBridge {
        PluginBridge::with_locks_made(Arc::new(Shared {
            state: Mutex::new(State::default()),
            answered: Condvar::new(),
            ui_thread: thread::current().id(),
            #[cfg(test)]
            parked: std::sync::atomic::AtomicUsize::new(0),
        }))
    }

    pub(crate) fn downgrade(&self) -> WeakBridge {
        WeakBridge(Arc::downgrade(&self.shared))
    }

    /// The state. Never poisoned in practice (no user code runs under the lock); a poisoned
    /// lock is taken over rather than spreading the panic to every thread.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets the native side every channel talks to, and tells it which channels have
    /// listeners already (the root view's, made before the host could set it). Ignored after
    /// [`close`](PluginBridge::close).
    ///
    /// The first native side also gets the UI calls held until now (made before it existed,
    /// by the root view's build, say: see [`Channel::call`]), with their ids and in call order,
    /// after the replayed `Listen`s (sorted by channel name).
    ///
    /// Hosts set it once. Replacing one ends every call sent to the old side with `HostGone`
    /// (the new side never heard of them); a late reply from the old side is then ignored.
    ///
    /// Call it on the UI thread (the one that made the `App`), before the first frame: from
    /// another thread, a UI call made meanwhile could reach the native side before the held
    /// calls or the replayed `Listen`s, and its `Cancel` before its `Call`. A debug assertion
    /// checks it.
    pub fn set_native(&self, native: Arc<dyn NativeSide>) {
        debug_assert_eq!(
            thread::current().id(),
            self.shared.ui_thread,
            "set_native runs on the UI thread, which orders it with the UI's calls"
        );
        let (old, listened, held) = {
            let mut state = self.lock();
            if state.closed {
                drop(state);
                drop(native);
                return;
            }
            let old = state.native.replace(Arc::clone(&native));
            if old.is_some() {
                state.end_pending();
                self.shared.answered.notify_all();
            }
            state.had_native = true;
            let held = std::mem::take(&mut state.held);
            // Pending before they are sent, so a reply from inside `send` finds them.
            for h in &held {
                let pending = Pending {
                    channel: h.channel,
                    sensitive: h.sensitive,
                    max_message: h.max_message,
                    waiter: Waiter::Ui,
                    token: None,
                    cancel_owed: false,
                };
                state.pending.insert(h.id, pending);
            }
            let mut listened: Vec<&'static str> = state.listening.keys().copied().collect();
            listened.sort_unstable();
            (old, listened, held)
        };
        drop(old);
        for channel in listened {
            native.send(Outgoing::Listen { channel });
        }
        let mut held = held.into_iter();
        let sent = catch_unwind(AssertUnwindSafe(|| {
            for mut h in held.by_ref() {
                let call = Outgoing::Call {
                    id: h.id,
                    channel: h.channel,
                    method: h.method,
                    sensitive: h.sensitive,
                    payload: std::mem::take(&mut h.payload),
                };
                if let Err(panic) = self.send_call(native.as_ref(), h.id, call) {
                    resume_unwind(panic);
                }
            }
        }));
        if let Err(panic) = sent {
            // `send_call` ended the one whose `send` panicked; the rest never went out. Their
            // payloads, not sent, are wiped as they drop.
            for h in held {
                self.reply(h.id, Err(PluginError::HostGone));
            }
            resume_unwind(panic);
        }
    }

    /// Sends the call `id`, already in the pending table, to `native`. When `send` panics, the
    /// call is ended ([`NativeSide::send`]) and the panic returned for the caller to re-raise
    /// once its own bookkeeping is done: a UI call gets `HostGone` through the inbox, a
    /// blocking call's entry is removed, since the thread that would take its answer is the
    /// one unwinding.
    fn send_call(&self, native: &dyn NativeSide, id: u64, call: Outgoing) -> thread::Result<()> {
        let sent = catch_unwind(AssertUnwindSafe(|| native.send(call)));
        if sent.is_err() {
            let mut state = self.lock();
            let ui = state
                .pending
                .remove(&id)
                .is_some_and(|p| matches!(p.waiter, Waiter::Ui));
            if ui {
                state.replies.push_back(Reply {
                    id,
                    result: Err(PluginError::HostGone),
                });
            }
        }
        sent
    }

    /// Any thread. Unknown, cancelled or already-answered ids are ignored (and wiped).
    /// Returns true when a UI callback is now waiting for `App::deliver_plugin`.
    pub fn reply(&self, id: u64, result: Result<Vec<u8>, PluginError>) -> bool {
        let mut result = result;
        let mut state = self.lock();
        let Some(pending) = state.pending.get_mut(&id) else {
            drop(state);
            wipe_result(&mut result);
            return false;
        };
        if result.as_ref().is_ok_and(|p| p.len() > pending.max_message) {
            wipe_result(&mut result);
            result = Err(PluginError::TooLarge);
        }
        let sensitive = pending.sensitive;
        match &mut pending.waiter {
            Waiter::Ui => {
                state.pending.remove(&id);
                let result = result.map(|bytes| Payload::new(bytes, sensitive));
                state.replies.push_back(Reply { id, result });
                true
            }
            Waiter::Blocking(slot @ None) => {
                *slot = Some(result.map(|bytes| Payload::new(bytes, sensitive)));
                self.shared.answered.notify_all();
                false
            }
            // Answered already, the caller not awake yet: a second reply.
            Waiter::Blocking(Some(_)) => {
                drop(state);
                wipe_result(&mut result);
                false
            }
        }
    }

    /// Any thread. Dropped when nobody listens. Returns true when queued for the UI thread.
    pub fn event(&self, channel: &str, event: u32, payload: Vec<u8>) -> bool {
        let mut payload = payload;
        let mut state = self.lock();
        let listening = state
            .listening
            .get_key_value(channel)
            .filter(|(_, l)| payload.len() <= l.max_message)
            .map(|(&name, _)| name);
        let Some(channel) = listening else {
            drop(state);
            wipe(&mut payload);
            return false;
        };
        if state.events.len() >= MAX_PENDING_EVENTS {
            // Wiped as it drops.
            state.events.pop_front();
            state.dropped_events = state.dropped_events.saturating_add(1);
        }
        let stamp = state.next_event;
        state.next_event += 1;
        state.events.push_back(Event {
            channel,
            stamp,
            event,
            payload,
        });
        true
    }

    /// Ends every pending call with `HostGone`, wakes blocked callers, refuses new calls.
    /// Lets go of the native side. Replies and events that arrived before stay queued for the
    /// UI thread.
    pub fn close(&self) {
        let native = {
            let mut state = self.lock();
            if state.closed {
                return;
            }
            state.closed = true;
            state.listening.clear();
            state.end_pending();
            // Never sent: wiped as they drop.
            let held = std::mem::take(&mut state.held);
            let ended = held.iter().map(|h| Reply {
                id: h.id,
                result: Err(PluginError::HostGone),
            });
            state.replies.extend(ended);
            drop(held);
            self.shared.answered.notify_all();
            state.native.take()
        };
        drop(native);
    }

    /// Starts a call for a UI callback and returns its id. A call that cannot go out (closed,
    /// over the limit, no native side, [`MAX_PENDING_CALLS`] pending) is answered through the
    /// inbox, never here. Before any
    /// native side was set, one is held instead (up to [`MAX_HELD_CALLS`]).
    ///
    /// Also returns the panic of a native side whose `send` panicked, for the caller to re-raise
    /// once it has registered the call's callback, so the `HostGone` queued for it is
    /// delivered.
    pub(crate) fn call_ui(
        &self,
        channel: &Channel,
        method: u32,
        payload: Vec<u8>,
    ) -> (u64, thread::Result<()>) {
        let mut payload = payload;
        let (id, native) = {
            let mut state = self.lock();
            let id = state.next_id();
            let refusal = state.refusal(channel, &payload);
            let hold = refusal == Some(PluginError::Missing)
                && !state.had_native
                && state.held.len() < MAX_HELD_CALLS;
            if hold {
                state.held.push_back(Held {
                    id,
                    channel: channel.name(),
                    method,
                    sensitive: channel.is_sensitive(),
                    max_message: channel.message_limit(),
                    payload,
                });
                return (id, Ok(()));
            }
            match refusal {
                Some(error) => {
                    state.replies.push_back(Reply {
                        id,
                        result: Err(error),
                    });
                    (id, None)
                }
                None => {
                    state.pending.insert(id, Pending::new(channel, Waiter::Ui));
                    (id, state.native.clone())
                }
            }
        };
        let sent = match native {
            Some(native) => self.send_call(
                native.as_ref(),
                id,
                Outgoing::Call {
                    id,
                    channel: channel.name(),
                    method,
                    sensitive: channel.is_sensitive(),
                    payload,
                },
            ),
            None => {
                if channel.is_sensitive() {
                    wipe(&mut payload);
                }
                Ok(())
            }
        };
        (id, sent)
    }

    /// Cancels a UI call: a pending one is ended and the native side told; a reply already
    /// queued for it is dropped (wiped if sensitive).
    pub(crate) fn cancel_ui(&self, id: u64) {
        let tell = {
            let mut state = self.lock();
            let was_pending = state
                .pending
                .get(&id)
                .is_some_and(|p| matches!(p.waiter, Waiter::Ui));
            let tell = if was_pending {
                let channel = state.pending.remove(&id).map(|p| p.channel);
                channel.zip(state.native.clone())
            } else {
                None
            };
            // Each dropped reply, or held call never sent, wipes itself; no user code runs in
            // its `Drop`.
            state.replies.retain(|r| r.id != id);
            state.held.retain(|h| h.id != id);
            tell
        };
        if let Some((channel, native)) = tell {
            native.send(Outgoing::Cancel { id, channel });
        }
    }

    /// Starts listening on `channel` for the UI thread; the first listener tells the native
    /// side. Each listener calls this (the largest limit is the channel's). Returns the stamp of the first event the new listener
    /// may hear.
    pub(crate) fn listen(&self, channel: &Channel) -> u64 {
        let (native, from) = {
            let mut state = self.lock();
            let from = state.next_event;
            if state.closed {
                return from;
            }
            let wanted = Listening {
                max_message: channel.message_limit(),
            };
            match state.listening.entry(channel.name()) {
                Entry::Occupied(mut e) => {
                    let l = e.get_mut();
                    l.max_message = l.max_message.max(wanted.max_message);
                    (None, from)
                }
                Entry::Vacant(e) => {
                    e.insert(wanted);
                    (state.native.clone(), from)
                }
            }
        };
        if let Some(native) = native {
            native.send(Outgoing::Listen {
                channel: channel.name(),
            });
        }
        from
    }

    /// The UI thread's last listener on `channel` left: tells the native side.
    pub(crate) fn unlisten(&self, channel: &'static str) {
        let native = {
            let mut state = self.lock();
            if state.listening.remove(channel).is_none() {
                return;
            }
            state.native.clone()
        };
        if let Some(native) = native {
            native.send(Outgoing::Unlisten { channel });
        }
    }

    /// Takes everything queued for the UI thread. Calls still held for a native side that was
    /// never set are answered `Missing` here, after the replies already queued: a delivery is
    /// the host saying it has none.
    pub(crate) fn take_inbox(&self) -> Inbox {
        let mut state = self.lock();
        if !state.had_native {
            // Never sent: wiped as they drop.
            let held = std::mem::take(&mut state.held);
            let missing = held.iter().map(|h| Reply {
                id: h.id,
                result: Err(PluginError::Missing),
            });
            state.replies.extend(missing);
            drop(held);
        }
        Inbox {
            replies: std::mem::take(&mut state.replies),
            events: std::mem::take(&mut state.events),
            dropped_events: std::mem::take(&mut state.dropped_events),
        }
    }

    /// Whether anything waits for the UI thread, held calls included (a delivery answers
    /// them `Missing`).
    pub(crate) fn has_work(&self) -> bool {
        let state = self.lock();
        !state.replies.is_empty()
            || !state.events.is_empty()
            || state.dropped_events > 0
            || !state.held.is_empty()
    }
}

impl State {
    fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    /// Ends every pending call with `HostGone`: a UI call's reply is queued (in id order), a
    /// parked caller's slot is filled (it takes it and removes the entry). The caller wakes
    /// the parked threads.
    fn end_pending(&mut self) {
        let State {
            pending, replies, ..
        } = self;
        let mut ui_calls = Vec::new();
        pending.retain(|&id, p| match &mut p.waiter {
            Waiter::Ui => {
                ui_calls.push(id);
                false
            }
            Waiter::Blocking(slot) => {
                slot.get_or_insert(Err(PluginError::HostGone));
                // The side that got the call is gone or replaced: no `Cancel` goes to it.
                p.cancel_owed = false;
                true
            }
        });
        ui_calls.sort_unstable();
        replies.extend(ui_calls.into_iter().map(|id| Reply {
            id,
            result: Err(PluginError::HostGone),
        }));
    }

    /// Why a call on `channel` with `payload` cannot go out, if it cannot.
    fn refusal(&self, channel: &Channel, payload: &[u8]) -> Option<PluginError> {
        if self.closed {
            Some(PluginError::HostGone)
        } else if payload.len() > channel.message_limit() {
            Some(PluginError::TooLarge)
        } else if self.native.is_none() {
            Some(PluginError::Missing)
        } else if self.pending.len() >= MAX_PENDING_CALLS {
            Some(PluginError::Busy)
        } else {
            None
        }
    }
}

impl Pending {
    fn new(channel: &Channel, waiter: Waiter) -> Pending {
        Pending {
            channel: channel.name(),
            sensitive: channel.is_sensitive(),
            max_message: channel.message_limit(),
            waiter,
            token: None,
            cancel_owed: false,
        }
    }
}

fn wipe_result(result: &mut Result<Vec<u8>, PluginError>) {
    if let Ok(payload) = result {
        wipe(payload);
    }
}

/// Zeroes a buffer that held a payload before it is freed.
pub(crate) fn wipe(buf: &mut Vec<u8>) {
    #[cfg(test)]
    WIPED.with(|w| w.set(w.get() + buf.len()));
    // `Vec::zeroize` zeroes the whole allocation, spare capacity too, and clears it.
    buf.zeroize();
}

#[cfg(test)]
thread_local! {
    /// Bytes [`wipe`] has zeroed on this thread, for tests that each copy is wiped.
    static WIPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The bytes [`wipe`] zeroes on this thread while `f` runs.
#[cfg(test)]
pub(crate) fn wiped_by(f: impl FnOnce()) -> usize {
    WIPED.with(|w| w.set(0));
    f();
    WIPED.with(std::cell::Cell::get)
}
