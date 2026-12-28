//! The thread-safe core of the plugin channel: the pending calls, the UI thread's inbox, and the
//! native side.
//!
//! The lock is never held while a [`NativeSide`] runs, so a native side may answer from inside
//! `send`. No user code runs here. The UI thread's callbacks live in
//! [`PluginUi`](super::channel::PluginUi).
//!
//! Input from the native side is not trusted. A reply or an event for an unknown id or channel is
//! dropped and its payload wiped, whatever the channel.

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

/// The most events that wait for the UI thread. Past it the oldest is dropped, and the next
/// delivery raises a `PluginEventsDropped` warning with the count.
pub const MAX_PENDING_EVENTS: usize = 1024;

/// The most UI calls held until the first native side is set ([`PluginBridge::set_native`]). Past
/// it a call is answered with `Missing`.
pub const MAX_HELD_CALLS: usize = 256;

/// The most calls of a bridge that wait for an answer, UI and blocking calls together. Past it a
/// new call fails with [`PluginError::Busy`] and is not sent.
///
/// A call stops counting when it is answered or cancelled
/// ([`CallHandle::cancel`](crate::plugin::CallHandle::cancel)), when the scope of a UI call is
/// disposed, and when a blocking call times out.
pub const MAX_PENDING_CALLS: usize = 4096;

/// The message limit of a [`Channel`] that sets none: 1 MiB.
pub(crate) const DEFAULT_MAX_MESSAGE: usize = 1 << 20;

/// Why a plugin call failed. `Debug` prints the length of a plugin's message and not its text.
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
    /// The plugin failed.
    Plugin {
        /// The plugin's error code.
        code: i32,
        /// A short description from the native side, such as the class name of an Android
        /// exception. Never a payload.
        message: String,
    },
    /// The `CancelToken` of a blocking call was cancelled.
    Cancelled,
    /// The timeout of a blocking call passed.
    TimedOut,
    /// The bridge closed, or its native side was replaced or panicked while it took the call.
    HostGone,
    /// A queue on the way to the plugin was full, and the call never reached it:
    /// [`MAX_PENDING_CALLS`], or a limit of the host's own. A later call can succeed.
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

/// A message from Rust to the native side.
///
/// The payload of a sensitive `Call` is wiped when the message drops. A native side that takes the
/// bytes out (`std::mem::take`) has to wipe them itself. `Debug` never prints a payload, and prints
/// its length only when the call is not sensitive.
#[derive(PartialEq, Eq)]
#[non_exhaustive]
pub enum Outgoing {
    /// Call `method`. The native side answers with one reply for `id`.
    Call {
        /// Names the call in its reply and in a later `Cancel`.
        id: u64,
        /// The channel's name.
        channel: &'static str,
        /// The method number, as the plugin defines it.
        method: u32,
        /// Whether the payload is a secret. Any copy of it has to be wiped.
        sensitive: bool,
        /// The encoded arguments ([`codec`](crate::plugin::codec)).
        payload: Vec<u8>,
    },
    /// Stop the call `id`. Its reply is no longer wanted.
    Cancel {
        /// The call to cancel.
        id: u64,
        /// The channel's name.
        channel: &'static str,
    },
    /// The channel has its first listener: start sending events.
    Listen {
        /// The channel's name.
        channel: &'static str,
    },
    /// The last listener left: stop sending events.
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
                // The length can give a secret away too.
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

/// The native end of every channel, which a host implements.
///
/// `send` runs on the thread that made the call, without the bridge's lock, so it may call
/// [`PluginBridge::reply`] at once. A message can still arrive after [`PluginBridge::close`], from
/// a caller that was already on its way. Ignore messages once the host is gone.
pub trait NativeSide: Send + Sync {
    /// Takes one message. If it panics on a `Call`, the bridge ends that call and passes the panic
    /// on. A UI call gets `HostGone`. A panic while [`PluginBridge::set_native`] sends the held
    /// calls ends the ones not sent yet too.
    fn send(&self, message: Outgoing);
}

/// The Rust end of the plugin channels, one per `App`. Thread-safe, and clones share it.
#[derive(Clone)]
pub struct PluginBridge {
    shared: Arc<Shared>,
}

impl fmt::Debug for PluginBridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PluginBridge").finish_non_exhaustive()
    }
}

/// For a native side, which the bridge itself holds.
pub(crate) struct WeakBridge(Weak<Shared>);

impl WeakBridge {
    pub(crate) fn upgrade(&self) -> Option<PluginBridge> {
        self.0.upgrade().map(|shared| PluginBridge { shared })
    }
}

struct Shared {
    state: Mutex<State>,
    /// Wakes blocking callers when their slot is filled.
    answered: Condvar,
    /// The thread the bridge was made on. A blocking call there would wait for itself.
    ui_thread: ThreadId,
    /// The callers waiting on `answered`.
    #[cfg(test)]
    parked: std::sync::atomic::AtomicUsize,
}

#[derive(Default)]
struct State {
    native: Option<Arc<dyn NativeSide>>,
    /// From then on no call is held.
    had_native: bool,
    closed: bool,
    /// UI calls made before the first native side was set, in call order. They are not in
    /// `pending`, so no reply can match them.
    held: VecDeque<Held>,
    /// Ids start at 1 and only grow.
    last_id: u64,
    pending: HashMap<u64, Pending>,
    /// For UI callbacks, in arrival order.
    replies: VecDeque<Reply>,
    /// For UI listeners, in arrival order.
    events: VecDeque<Event>,
    /// Since the last delivery.
    dropped_events: u64,
    /// The stamp of the next event. A listener hears only events stamped after it started.
    next_event: u64,
    /// The channels with a listener on the UI thread.
    listening: HashMap<&'static str, Listening>,
}

struct Pending {
    channel: &'static str,
    sensitive: bool,
    max_message: usize,
    waiter: Waiter,
    /// The number of the blocking call's `CancelToken`.
    token: Option<u64>,
    /// The token was cancelled while the call waited. The caller has to send the native side a
    /// `Cancel`.
    cancel_owed: bool,
}

enum Waiter {
    /// A callback on the UI thread. Its reply goes to the inbox.
    Ui,
    /// A parked thread, which takes the result from here.
    Blocking(Option<Result<Payload, PluginError>>),
}

/// A UI call that waits for the first native side. A sensitive payload is wiped if it is never
/// sent.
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

/// A reply that waits for the UI thread.
pub(crate) struct Reply {
    pub(crate) id: u64,
    pub(crate) result: Result<Payload, PluginError>,
}

/// An event that waits for the UI thread. Wiped on every channel, because a `Listen` carries no
/// flag and the two halves could disagree on whether the channel is secret.
pub(crate) struct Event {
    pub(crate) channel: &'static str,
    /// See `State::next_event`.
    pub(crate) stamp: u64,
    pub(crate) event: u32,
    pub(crate) payload: Vec<u8>,
}

impl Drop for Event {
    fn drop(&mut self) {
        wipe(&mut self.payload);
    }
}

/// What the UI thread takes in one delivery.
pub(crate) struct Inbox {
    pub(crate) replies: VecDeque<Reply>,
    pub(crate) events: VecDeque<Event>,
    pub(crate) dropped_events: u64,
}

impl PluginBridge {
    /// Has to be called on the UI thread.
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

    /// No user code runs under the lock, so the state of a poisoned one is whole.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets the native side that every channel talks to. It gets a `Listen` for each channel that
    /// already has listeners, and then the calls held since the root view's build. Ignored after
    /// [`close`](PluginBridge::close).
    ///
    /// A replaced native side's calls end with `HostGone`, and its late replies are ignored.
    ///
    /// Call it on the UI thread, before the first frame. From another thread, a call made meanwhile
    /// could overtake the held ones. A debug assertion checks this.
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
            // Pending before they are sent, so that a reply from inside `send` finds them.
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
            // `send_call` has ended the call that panicked. These were never sent.
            for h in held {
                self.reply(h.id, Err(PluginError::HostGone));
            }
            resume_unwind(panic);
        }
    }

    /// Sends the pending call `id` to `native`. When `send` panics, the call is ended and the panic
    /// returned, for the caller to re-raise when its own state is in order. A blocking call's entry
    /// is just removed, because the thread that waits for it is the one that panics.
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

    /// Answers the call `id`, from any thread. Ids that are unknown, cancelled or already answered
    /// are ignored. Returns true when a UI callback now waits for `App::deliver_plugin`.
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
            // A second reply, before the caller took the first.
            Waiter::Blocking(Some(_)) => {
                drop(state);
                wipe_result(&mut result);
                false
            }
        }
    }

    /// Queues an event for the UI thread, from any thread. Returns false when nobody listens or the
    /// payload is over the channel's limit.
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

    /// Ends every pending call with `HostGone`, refuses new ones and lets go of the native side.
    /// Replies and events that have arrived are still delivered.
    pub fn close(&self) {
        let native = {
            let mut state = self.lock();
            if state.closed {
                return;
            }
            state.closed = true;
            state.listening.clear();
            state.end_pending();
            state.end_held(&PluginError::HostGone);
            self.shared.answered.notify_all();
            state.native.take()
        };
        drop(native);
    }

    /// Starts a call for a UI callback and returns its id. A call that cannot go out is held for
    /// the first native side or answered through the inbox.
    ///
    /// Also returns the panic of a native side's `send`. The caller has to register its callback
    /// before it re-raises the panic, so that the queued `HostGone` is delivered.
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

    /// Cancels a UI call: tells the native side if it is pending, and drops a queued reply.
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
            state.replies.retain(|r| r.id != id);
            state.held.retain(|h| h.id != id);
            tell
        };
        if let Some((channel, native)) = tell {
            native.send(Outgoing::Cancel { id, channel });
        }
    }

    /// Adds a listener on `channel` and tells the native side about the first one. Returns the
    /// stamp of the first event it may hear. The largest limit of the listeners applies to the
    /// channel.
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

    /// Tells the native side that the last listener on `channel` left.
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

    /// Takes everything queued for the UI thread. When no native side was ever set, the held calls
    /// are answered with `Missing`.
    pub(crate) fn take_inbox(&self) -> Inbox {
        let mut state = self.lock();
        if !state.had_native {
            state.end_held(&PluginError::Missing);
        }
        Inbox {
            replies: std::mem::take(&mut state.replies),
            events: std::mem::take(&mut state.events),
            dropped_events: std::mem::take(&mut state.dropped_events),
        }
    }

    /// Whether anything waits for the UI thread, held calls included.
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

    /// Ends every pending call with `HostGone`. UI replies are queued in the order of their ids.
    /// The caller has to wake the parked threads.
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
                // The native side that got the call is gone, so it needs no `Cancel`.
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

    /// Answers every held call with `error`. Their payloads are wiped as they drop.
    fn end_held(&mut self, error: &PluginError) {
        let ended = std::mem::take(&mut self.held).into_iter().map(|h| Reply {
            id: h.id,
            result: Err(error.clone()),
        });
        self.replies.extend(ended);
    }

    /// Why a call on `channel` cannot go out, if it cannot.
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

pub(crate) fn wipe(buf: &mut Vec<u8>) {
    #[cfg(test)]
    WIPED.with(|w| w.set(w.get() + buf.len()));
    // `Vec::zeroize` covers the spare capacity too.
    buf.zeroize();
}

#[cfg(test)]
thread_local! {
    /// The bytes wiped on this thread.
    static WIPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The bytes that `f` wipes on this thread.
#[cfg(test)]
pub(crate) fn wiped_by(f: impl FnOnce()) -> usize {
    WIPED.with(|w| w.set(0));
    f();
    WIPED.with(std::cell::Cell::get)
}
