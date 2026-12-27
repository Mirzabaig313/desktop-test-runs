//! The blocking front end of a plugin channel: a handle other threads may use, and the
//! [`CancelToken`] that ends a session's blocking calls and other work off the UI thread, such
//! as the image ports' calls.
//!
//! Lock order: a token's lock, then the bridge's lock. The bridge never takes a token's lock.
//!
//! Invariants:
//! - `call_with` checks the token's flag, registers its pending entry (with the token's
//!   number) and hands its `Call` to the native side, all inside one hold of the token's lock.
//!   `cancel` sets the flag and marks the token's unanswered entries inside the same lock (and,
//!   for the marking, the bridge's). So once `cancel` returns, each call of the token either
//!   was refused with nothing sent, or was sent and has been marked, or had its answer already
//!   (a reply, or `HostGone`), or timed out and was removed (its `Cancel` sent by its caller).
//! - `cancel` walks one bridge: the one the token remembers. So a token serves the calls of one
//!   bridge at a time. A call on another bridge is refused (fails closed) while the remembered
//!   bridge is alive and open; once it is dropped or closed, every call on it has its answer
//!   and the token takes the new bridge.
//! - A marked entry's slot holds `Cancelled` and it owes the native side a `Cancel`. Only its
//!   own caller removes it, and that caller sends the `Cancel` on its own thread, after its
//!   `Call`, holding neither lock.
//! - `cancel` builds no message, calls no native side and waits for no parked caller. It may
//!   wait for one `NativeSide::send` of a `Call` in progress, which holds the token's lock.
//! - The bridge's lock is never held while a native side runs. The token's lock is held across
//!   that one `send`, so a native side must not use the token from inside `send`: on the same
//!   thread that would wait forever, so debug builds panic instead.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(test)]
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::bridge::{PluginBridge, PluginError, WeakBridge, wipe};
use super::channel::Channel;
use super::payload::Payload;

/// `Send + Sync + Clone`.
#[derive(Clone, Debug)]
pub struct BlockingChannel {
    bridge: PluginBridge,
    channel: Channel,
}

impl BlockingChannel {
    pub(super) fn new(bridge: PluginBridge, channel: Channel) -> BlockingChannel {
        BlockingChannel { bridge, channel }
    }

    /// Parks the calling thread until the reply, `timeout`, or `close`. Never call it on
    /// the UI thread (a debug assertion; the bridge records the UI thread's id).
    /// On timeout the native side gets `Outgoing::Cancel`.
    ///
    /// A call that cannot go out (no native side, over the limit, after `close`) fails at
    /// once: unlike a UI call, it is never held for a native side that may never come, so
    /// with none set yet it is `Missing` at once. On a sensitive channel the [`Payload`] wipes
    /// itself when the caller drops it.
    ///
    /// # Errors
    ///
    /// [`PluginError::TimedOut`] after `timeout`; [`PluginError::Missing`] with no native side or no
    /// such plugin; [`PluginError::TooLarge`] over the channel's limit; [`PluginError::Busy`] when
    /// the native side's queue is full; [`PluginError::HostGone`] once the bridge is closed; and
    /// whatever error the plugin answers.
    pub fn call(
        &self,
        method: u32,
        payload: Vec<u8>,
        timeout: Duration,
    ) -> Result<Payload, PluginError> {
        self.bridge
            .call_blocking(&self.channel, method, payload, timeout)
    }

    /// [`call`](Self::call), ended early by `token`: called on any thread but the UI thread
    /// (a debug assertion), usually a session's worker.
    ///
    /// If `token` was cancelled already, it fails `Err(PluginError::Cancelled)` at once, with
    /// nothing sent, and `payload` is wiped whatever the channel. That check comes first, so
    /// it is `Cancelled` even on a closed bridge. Otherwise it fails or is sent as `call` is;
    /// when [`CancelToken::cancel`] runs while it waits, it wakes, sends the native side
    /// `Outgoing::Cancel` (from this thread, after its `Call`), and returns `Cancelled`. A
    /// reply that arrived before the cancel is returned instead, and no `Cancel` is sent.
    ///
    /// A token serves one bridge (one `App`): the first it is used on, until that bridge is
    /// closed or gone. A call on another bridge before then fails `Cancelled` the same way,
    /// nothing sent and `payload` wiped, after a debug assertion. That refusal is the same
    /// `Cancelled` a cancelled token gives: a caller that must tell them apart checks
    /// [`CancelToken::is_cancelled`] before the call.
    ///
    /// # Errors
    ///
    /// [`PluginError::Cancelled`] as above, and every error of [`BlockingChannel::call`].
    pub fn call_with(
        &self,
        method: u32,
        payload: Vec<u8>,
        timeout: Duration,
        token: &CancelToken,
    ) -> Result<Payload, PluginError> {
        // A `Payload` until the assertion has passed, so its panic wipes the bytes.
        let payload = Payload::new(payload, true);
        self.bridge.assert_off_ui_thread();
        let payload = std::mem::take(&mut *payload.into_vec());
        // Declared before the token's guard so it drops after it: it may hold a bridge's last
        // reference.
        let mut remembered = None;
        let id = {
            let mut guarded = token.lock();
            let _sending = SendingWith::mark(token);
            let cancelled = guarded.cancelled;
            if cancelled || guarded.serves_another(&self.bridge, &mut remembered) {
                drop(guarded);
                let mut payload = payload;
                wipe(&mut payload);
                debug_assert!(cancelled, "a `CancelToken` serves calls on one bridge");
                return Err(PluginError::Cancelled);
            }
            // Registered and sent while the token's lock is held: see the module's invariants.
            let number = Some(token.shared.number);
            self.bridge
                .send_blocking(&self.channel, method, payload, number)?
        };
        drop(remembered);
        self.bridge.wait_for_answer(&self.channel, id, timeout)
    }
}

impl Guarded {
    /// Whether the token serves another bridge that can still carry calls (alive and open)
    /// while `bridge` is open too: a call on `bridge` would then escape `cancel`'s walk. If
    /// another open bridge is remembered and `bridge` is closed, nothing changes (the call ends
    /// `HostGone` with nothing sent). Otherwise the token remembers `bridge`, closed or not (a
    /// closed one holds no call to cancel, and the next open bridge replaces it). Runs under the
    /// token's lock and takes the bridges' locks (the lock order); a bridge it had to hold
    /// strongly is left in `remembered`, for the caller to drop after the token's lock.
    fn serves_another(
        &mut self,
        bridge: &PluginBridge,
        remembered: &mut Option<PluginBridge>,
    ) -> bool {
        if self.bridge.as_ref().is_some_and(|known| known.is(bridge)) {
            return false;
        }
        *remembered = self.bridge.as_ref().and_then(WeakBridge::upgrade);
        if remembered.as_ref().is_some_and(|other| !other.is_closed()) {
            return !bridge.is_closed();
        }
        self.bridge = Some(bridge.downgrade());
        false
    }
}

#[cfg(debug_assertions)]
thread_local! {
    /// The number of the token whose lock this thread holds in `call_with` (across the native
    /// side's `send`), or 0. One number only: while a `send` for token T1 makes a call with
    /// token T2 on the same thread, a use of T1 there is not caught (it waits forever).
    static SENDING_WITH: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Marks this thread, in debug builds, as holding a token's lock in `call_with`, so a native
/// side that uses the token from inside `send` panics instead of waiting forever on the lock
/// its own thread holds. Lets go of the mark when dropped, a panic included.
struct SendingWith {
    #[cfg(debug_assertions)]
    previous: u64,
}

impl SendingWith {
    fn mark(token: &CancelToken) -> SendingWith {
        #[cfg(debug_assertions)]
        {
            let previous = SENDING_WITH.with(|s| s.replace(token.shared.number));
            SendingWith { previous }
        }
        #[cfg(not(debug_assertions))]
        {
            let _ = token;
            SendingWith {}
        }
    }
}

#[cfg(debug_assertions)]
impl Drop for SendingWith {
    fn drop(&mut self) {
        SENDING_WITH.with(|s| s.set(self.previous));
    }
}

/// Ends work that runs off the UI thread: a session's blocking plugin calls, and the calls of
/// the image ports ([`ImageDecoder`](crate::image::ImageDecoder),
/// [`AssetReader`](crate::image::AssetReader), [`FileReader`](crate::image::FileReader)),
/// which check [`is_cancelled`](Self::is_cancelled) between their steps. Make one per session
/// or job, pass it to each [`BlockingChannel::call_with`] or port call of that work, and
/// [`cancel`](Self::cancel) it when the work is no longer wanted (sign-out, lock).
/// `Send + Sync + Clone`: clones share one state. A token that no blocking call has used is a
/// flag: `cancel` sets it and `is_cancelled` reads it, with no bridge involved.
///
/// A cancelled token stays cancelled: make a new one for the next session. Its blocking calls
/// fail [`PluginError::Cancelled`] (the image ports answer `ImageError::Cancelled`): the app
/// cancelled them. That is not
/// [`PluginError::HostGone`], which means the bridge closed or its native side was replaced.
///
/// `Debug` shows the token's number and whether it is cancelled, nothing else.
#[derive(Clone)]
pub struct CancelToken {
    shared: Arc<TokenShared>,
}

struct TokenShared {
    /// Names the token in the bridge's pending table; from its own counter.
    number: u64,
    guarded: Mutex<Guarded>,
    /// Told when a `cancel` finds the token's lock held, for tests that must know the
    /// canceller waits on it.
    #[cfg(test)]
    contended: Mutex<Option<mpsc::Sender<()>>>,
}

struct Guarded {
    cancelled: bool,
    /// The bridge of the token's calls, held weakly so `cancel` costs nothing when it is gone.
    bridge: Option<WeakBridge>,
}

/// The last token number handed out; numbers start at 1.
static LAST_TOKEN: AtomicU64 = AtomicU64::new(0);

impl CancelToken {
    /// A token not cancelled, for a new session. Any thread; needs no runtime and no bridge.
    /// Allocates its shared state (and, where std's mutex is made on first use, that mutex).
    pub fn new() -> CancelToken {
        let number = LAST_TOKEN.fetch_add(1, Ordering::Relaxed) + 1;
        let token = CancelToken {
            shared: Arc::new(TokenShared {
                number,
                guarded: Mutex::new(Guarded {
                    cancelled: false,
                    bridge: None,
                }),
                #[cfg(test)]
                contended: Mutex::default(),
            }),
        };
        // Where std's mutex is a pthread mutex made on first use (macOS, iOS), that first
        // lock allocates: take it here, so a UI-thread `cancel` of an unused token does not.
        drop(token.lock());
        token
    }

    /// Cancels the token. Any thread, the UI thread included (sign-out, lock).
    ///
    /// Every call of this token waiting for its answer wakes and fails `Cancelled` (each sends
    /// its own `Cancel` to the native side, on its own thread); every later call made with it
    /// fails `Cancelled` with nothing sent. Once it returns, no `Call` of this token reaches
    /// the native side. A call already answered keeps its answer. Calling it again changes
    /// nothing.
    ///
    /// It allocates nothing on the calling thread (the token's and the bridge's locks are made
    /// when they are; it frees the bridge only if it held the last reference to it), calls no
    /// native side and waits for no parked caller or network;
    /// it may wait for one call of this token whose `Call` is being handed to the native side
    /// (a queue push on Android). So a native side must not use the token (nor its `Debug`)
    /// from inside `NativeSide::send`.
    pub fn cancel(&self) {
        #[cfg(test)]
        self.report_if_contended();
        let mut guarded = self.lock();
        guarded.cancelled = true;
        let bridge = guarded.bridge.as_ref().and_then(WeakBridge::upgrade);
        if let Some(bridge) = &bridge {
            bridge.cancel_token_calls(self.shared.number);
        }
        drop(guarded);
        // Let go outside the token's lock: it may be the bridge's last reference.
        drop(bridge);
    }

    /// Whether [`cancel`](Self::cancel) has run on this token or a clone. Any thread; like
    /// `cancel`, it may wait for one `Call` of this token being handed to the native side.
    pub fn is_cancelled(&self) -> bool {
        self.lock().cancelled
    }

    /// The token's state. A poisoned lock (a native side that panicked in `send`) is taken
    /// over: the flag and the bridge are only ever written whole.
    fn lock(&self) -> MutexGuard<'_, Guarded> {
        #[cfg(debug_assertions)]
        assert_ne!(
            SENDING_WITH.with(std::cell::Cell::get),
            self.shared.number,
            "a native side used the `CancelToken` of the call it was handed inside \
             `NativeSide::send`, whose caller holds the token's lock"
        );
        self.shared
            .guarded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The token's number, as the bridge's pending table names it.
    #[cfg(test)]
    pub(crate) fn number(&self) -> u64 {
        self.shared.number
    }

    /// The next `cancel` that finds the token's lock held by another thread says so here,
    /// before it waits for the lock.
    #[cfg(test)]
    pub(crate) fn report_a_contended_cancel(&self) -> mpsc::Receiver<()> {
        let (tx, rx) = mpsc::channel();
        *self
            .shared
            .contended
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(tx);
        rx
    }

    #[cfg(test)]
    fn report_if_contended(&self) {
        let held = matches!(
            self.shared.guarded.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        );
        let mut contended = self
            .shared
            .contended
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if held && let Some(tx) = contended.take() {
            let _ = tx.send(());
        }
    }
}

impl Default for CancelToken {
    /// The same as [`CancelToken::new`].
    fn default() -> CancelToken {
        CancelToken::new()
    }
}

impl fmt::Debug for CancelToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CancelToken")
            .field("number", &self.shared.number)
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}
