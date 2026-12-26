//! A blocking call: the caller's thread parks until the reply, its timeout, `close`, or the
//! cancel of its `CancelToken`; and that cancel's walk of the pending table.
//!
//! The token's half and the lock order are described in `plugin/blocking.rs`. Here the
//! bridge's lock is never held while a native side runs or while the thread parks (the
//! condition variable lets go of it).

use std::panic::resume_unwind;
use std::sync::{Arc, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::{
    NativeSide, Outgoing, Pending, PluginBridge, PluginError, Shared, State, Waiter, WeakBridge,
    wipe,
};
use crate::plugin::channel::Channel;
use crate::plugin::payload::Payload;

impl PluginBridge {
    /// The bridge over `shared`, its lock and condition variable used once. On Apple targets
    /// std boxes a pthread mutex and condvar on first use; a `cancel` on the UI thread must not
    /// be that first use.
    pub(super) fn with_locks_made(shared: Arc<Shared>) -> PluginBridge {
        drop(shared.state.lock().unwrap_or_else(PoisonError::into_inner));
        shared.answered.notify_all();
        PluginBridge { shared }
    }

    /// Parks the calling thread until the reply, `timeout`, or `close`; on timeout the native
    /// side gets `Cancel`.
    pub(crate) fn call_blocking(
        &self,
        channel: &Channel,
        method: u32,
        payload: Vec<u8>,
        timeout: Duration,
    ) -> Result<Payload, PluginError> {
        self.assert_off_ui_thread();
        let id = self.send_blocking(channel, method, payload, None)?;
        self.wait_for_answer(channel, id, timeout)
    }

    pub(crate) fn assert_off_ui_thread(&self) {
        debug_assert_ne!(
            thread::current().id(),
            self.shared.ui_thread,
            "a blocking plugin call on the UI thread would wait on itself"
        );
    }

    /// Registers a blocking call (with the number of its `CancelToken`, if any) under the
    /// bridge's lock, then sends its `Call` outside it. Returns its id, or the refusal: closed
    /// `HostGone`, over the limit `TooLarge`, no native side `Missing`, [`MAX_PENDING_CALLS`]
    /// pending `Busy` (a sensitive payload wiped, nothing registered or sent).
    ///
    /// [`MAX_PENDING_CALLS`]: super::MAX_PENDING_CALLS
    pub(crate) fn send_blocking(
        &self,
        channel: &Channel,
        method: u32,
        payload: Vec<u8>,
        token: Option<u64>,
    ) -> Result<u64, PluginError> {
        let mut payload = payload;
        let (id, native) = {
            let mut state = self.lock();
            let id = state.next_id();
            if let Some(error) = state.refusal(channel, &payload) {
                drop(state);
                if channel.is_sensitive() {
                    wipe(&mut payload);
                }
                return Err(error);
            }
            let mut pending = Pending::new(channel, Waiter::Blocking(None));
            pending.token = token;
            state.pending.insert(id, pending);
            // `refusal` checked there is one.
            (id, state.native.clone())
        };
        if let Some(native) = native {
            let call = Outgoing::Call {
                id,
                channel: channel.name(),
                method,
                sensitive: channel.is_sensitive(),
                payload,
            };
            if let Err(panic) = self.send_call(native.as_ref(), id, call) {
                resume_unwind(panic);
            }
        }
        Ok(id)
    }

    /// Parks until the call `id` is answered (its reply, `close`, a replaced native side, or
    /// its token's cancel) or `timeout` passes, and takes the answer. A cancelled call sends
    /// the `Cancel` it owes, as a timed-out one does, after letting go of the lock.
    pub(crate) fn wait_for_answer(
        &self,
        channel: &Channel,
        id: u64,
        timeout: Duration,
    ) -> Result<Payload, PluginError> {
        // `None` when the timeout is too long to add: then it waits for an answer only.
        let deadline = Instant::now().checked_add(timeout);
        let mut state = self.lock();
        loop {
            let Some(pending) = state.pending.get_mut(&id) else {
                // Only this thread removes a blocking entry: not reached.
                return Err(PluginError::HostGone);
            };
            let cancel_owed = pending.cancel_owed;
            if let Waiter::Blocking(slot) = &mut pending.waiter
                && let Some(result) = slot.take()
            {
                state.pending.remove(&id);
                if cancel_owed {
                    send_cancel(state, id, channel);
                }
                return result;
            }
            let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            if left.is_some_and(|left| left.is_zero()) {
                state.pending.remove(&id);
                send_cancel(state, id, channel);
                return Err(PluginError::TimedOut);
            }
            state = self.park(state, left);
        }
    }

    /// Waits on `answered` (at most `left`, when given), letting go of the lock meanwhile.
    fn park<'a>(
        &'a self,
        state: MutexGuard<'a, State>,
        left: Option<Duration>,
    ) -> MutexGuard<'a, State> {
        #[cfg(test)]
        self.shared
            .parked
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let answered = &self.shared.answered;
        let state = match left {
            None => answered.wait(state).unwrap_or_else(PoisonError::into_inner),
            Some(left) => {
                let woken = answered.wait_timeout(state, left);
                woken.unwrap_or_else(PoisonError::into_inner).0
            }
        };
        #[cfg(test)]
        self.shared
            .parked
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        state
    }

    /// Ends every unanswered blocking call made with token `token`: its slot gets `Cancelled`
    /// and a `Cancel` owed, and the parked callers are woken. A call whose slot already holds
    /// an answer keeps it. Builds no message, calls no native side, allocates nothing on
    /// the calling thread (the lock and condvar were used in `with_locks_made`).
    pub(crate) fn cancel_token_calls(&self, token: u64) {
        let mut state = self.lock();
        let mut woke = false;
        for pending in state.pending.values_mut() {
            if pending.token == Some(token)
                && let Waiter::Blocking(slot @ None) = &mut pending.waiter
            {
                *slot = Some(Err(PluginError::Cancelled));
                pending.cancel_owed = true;
                woke = true;
            }
        }
        drop(state);
        if woke {
            self.shared.answered.notify_all();
        }
    }

    /// Whether [`close`](PluginBridge::close) has run: from then on every call is refused.
    pub(crate) fn is_closed(&self) -> bool {
        self.lock().closed
    }

    /// Blocking callers parked on this bridge now. A caller counted here holds the lock or
    /// waits on `answered`, so once the test sees it, the next taker of the lock finds it
    /// waiting.
    #[cfg(test)]
    pub(crate) fn parked_callers(&self) -> usize {
        self.shared.parked.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Calls in the pending table now, UI and blocking: what [`MAX_PENDING_CALLS`] counts.
    ///
    /// [`MAX_PENDING_CALLS`]: super::MAX_PENDING_CALLS
    #[cfg(test)]
    pub(crate) fn pending_calls(&self) -> usize {
        self.lock().pending.len()
    }
}

impl WeakBridge {
    /// Whether this is a handle of `bridge`, alive or not: compares addresses, which stay
    /// taken while this handle exists.
    pub(crate) fn is(&self, bridge: &PluginBridge) -> bool {
        std::ptr::eq(self.0.as_ptr(), Arc::as_ptr(&bridge.shared))
    }
}

/// Tells the current native side, if any, to stop the call `id`, after letting go of the lock.
fn send_cancel(state: MutexGuard<'_, State>, id: u64, channel: &Channel) {
    let native: Option<Arc<dyn NativeSide>> = state.native.clone();
    drop(state);
    if let Some(native) = native {
        native.send(Outgoing::Cancel {
            id,
            channel: channel.name(),
        });
    }
}
