//! Blocking plugin calls from other threads, and the [`CancelToken`] that ends them.
//!
//! Lock order: a token's lock, then the bridge's. The bridge never takes a token's lock.
//!
//! - `call_with` checks the flag, registers the call and hands it to the native side under one hold
//!   of the token's lock. `cancel` sets the flag and marks the waiting calls under the same lock.
//!   After `cancel` returns, no call of the token can reach the native side.
//! - A token serves one bridge at a time, because `cancel` marks the calls of the bridge it
//!   remembers.
//! - A marked call owes the native side a `Cancel`. Its own caller sends it, after the `Call` and
//!   without either lock.
//! - The token's lock is held during `NativeSide::send`, so a native side must not use the token
//!   there. It would wait for itself, and debug builds panic instead.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(test)]
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::bridge::{PluginBridge, PluginError, WeakBridge, wipe};
use super::channel::Channel;
use super::payload::Payload;

/// Makes blocking calls on a channel from any thread but the UI thread. Get one from
/// [`Channel::blocking`].
#[derive(Clone, Debug)]
pub struct BlockingChannel {
    bridge: PluginBridge,
    channel: Channel,
}

impl BlockingChannel {
    pub(super) fn new(bridge: PluginBridge, channel: Channel) -> BlockingChannel {
        BlockingChannel { bridge, channel }
    }

    /// Calls `method` and parks the thread until the reply, the timeout, or the end of the bridge.
    /// Never call it on the UI thread, which a debug assertion checks. After a timeout the native
    /// side gets `Outgoing::Cancel`.
    ///
    /// Unlike [`Channel::call`], it is not held when no native side is set yet.
    ///
    /// # Errors
    ///
    /// - [`PluginError::TimedOut`] after `timeout`.
    /// - [`PluginError::Missing`] without a native side or such a plugin.
    /// - [`PluginError::TooLarge`] over the channel's limit.
    /// - [`PluginError::Busy`] when a queue is full.
    /// - [`PluginError::HostGone`] once the bridge is closed.
    /// - The plugin's own error.
    pub fn call(
        &self,
        method: u32,
        payload: Vec<u8>,
        timeout: Duration,
    ) -> Result<Payload, PluginError> {
        self.bridge
            .call_blocking(&self.channel, method, payload, timeout)
    }

    /// Like [`call`](Self::call), but [`CancelToken::cancel`] ends it early. A cancelled call tells
    /// the native side with `Outgoing::Cancel`. A reply that arrived before the cancel is still
    /// returned.
    ///
    /// A token serves the calls of one `App` at a time. A call on another one's bridge fails with
    /// `Cancelled`, after a debug assertion, while the first bridge is open.
    ///
    /// # Errors
    ///
    /// Those of [`BlockingChannel::call`], and [`PluginError::Cancelled`]. If the token was
    /// cancelled before the call, nothing is sent and `payload` is wiped on every channel.
    pub fn call_with(
        &self,
        method: u32,
        payload: Vec<u8>,
        timeout: Duration,
        token: &CancelToken,
    ) -> Result<Payload, PluginError> {
        // A `Payload`, so that a failed assertion wipes the bytes.
        let payload = Payload::new(payload, true);
        self.bridge.assert_off_ui_thread();
        let payload = std::mem::take(&mut *payload.into_vec());
        // It can hold the bridge's last reference, so it has to drop after the token's guard.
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
            // Registered and sent under the token's lock, see the module's doc.
            let number = Some(token.shared.number);
            self.bridge
                .send_blocking(&self.channel, method, payload, number)?
        };
        drop(remembered);
        self.bridge.wait_for_answer(&self.channel, id, timeout)
    }
}

impl Guarded {
    /// Whether the token serves another open bridge, whose calls `cancel` would then miss.
    /// Otherwise the token remembers `bridge`. A call on a closed `bridge` changes nothing, because
    /// it fails with `HostGone` anyway.
    ///
    /// Called under the token's lock. The other bridge is left in `remembered`, for the caller to
    /// drop after that lock.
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
    /// The token whose lock this thread holds in `call_with`, or 0. Only the innermost one: when a
    /// `send` makes a call with a second token, a use of the first is not caught.
    static SENDING_WITH: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Marks this thread as holding a token's lock, so that debug builds panic when a native side uses
/// the token inside `send`.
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

/// Ends work off the UI thread: blocking plugin calls ([`BlockingChannel::call_with`]) and the
/// image ports' calls ([`ImageDecoder`](crate::image::ImageDecoder),
/// [`AssetReader`](crate::image::AssetReader), [`FileReader`](crate::image::FileReader)). Make one
/// per session or job and [`cancel`](Self::cancel) it when the work is no longer wanted, for
/// example when the app locks. Clones share one state.
///
/// A cancelled token stays cancelled. Make a new one for the next session.
#[derive(Clone)]
pub struct CancelToken {
    shared: Arc<TokenShared>,
}

struct TokenShared {
    /// Names the token in the bridge's table of pending calls.
    number: u64,
    guarded: Mutex<Guarded>,
    /// Told when a `cancel` has to wait for the token's lock.
    #[cfg(test)]
    contended: Mutex<Option<mpsc::Sender<()>>>,
}

struct Guarded {
    cancelled: bool,
    /// The bridge of the token's calls.
    bridge: Option<WeakBridge>,
}

/// Numbers start at 1.
static LAST_TOKEN: AtomicU64 = AtomicU64::new(0);

impl CancelToken {
    /// A new token. It can be made on any thread and needs no runtime.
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
        // On Apple targets std allocates the mutex at its first use. Doing it here keeps a `cancel`
        // on the UI thread free of allocations.
        drop(token.lock());
        token
    }

    /// Cancels the token, from any thread.
    ///
    /// Its waiting calls wake up and fail with `Cancelled`, and later calls fail without being
    /// sent. A call that is already answered keeps its answer.
    ///
    /// It does not wait for the calls to end. It can wait for a native side that is just taking a
    /// call of this token, so a native side must not use the token inside `NativeSide::send`.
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
        // It can be the bridge's last reference, so it drops outside the token's lock.
        drop(bridge);
    }

    /// Whether [`cancel`](Self::cancel) was called on this token or a clone.
    pub fn is_cancelled(&self) -> bool {
        self.lock().cancelled
    }

    /// The state behind a poisoned lock is whole, because each field is written in one step.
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

    #[cfg(test)]
    pub(crate) fn number(&self) -> u64 {
        self.shared.number
    }

    /// The next `cancel` that finds the lock held sends a message before it waits.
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
