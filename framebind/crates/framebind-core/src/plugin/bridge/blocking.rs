//! Blocking calls, and the part of a `CancelToken`'s cancel that marks them. `plugin/blocking.rs`
//! describes the lock order.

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
    /// Uses the lock and the condition variable once. On Apple targets std allocates them at their
    /// first use, and that must not be a `cancel` on the UI thread.
    pub(super) fn with_locks_made(shared: Arc<Shared>) -> PluginBridge {
        drop(shared.state.lock().unwrap_or_else(PoisonError::into_inner));
        shared.answered.notify_all();
        PluginBridge { shared }
    }

    /// See [`BlockingChannel::call`](crate::plugin::BlockingChannel::call).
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

    /// Registers a blocking call, sends it and returns its id. `token` is the number of its
    /// `CancelToken`. When the call is refused, nothing is registered or sent.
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

    /// Parks until the call `id` is answered or `timeout` passes. Sends the `Cancel` of a call that
    /// timed out or was cancelled.
    pub(crate) fn wait_for_answer(
        &self,
        channel: &Channel,
        id: u64,
        timeout: Duration,
    ) -> Result<Payload, PluginError> {
        // `None` for a timeout that is too long to add. The call then waits without one.
        let deadline = Instant::now().checked_add(timeout);
        let mut state = self.lock();
        loop {
            let Some(pending) = state.pending.get_mut(&id) else {
                // Not reached: only this thread removes the entry.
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

    /// Waits on `answered`, which lets go of the lock meanwhile.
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

    /// Ends the waiting calls of a token with `Cancelled`. A call that has its answer keeps it.
    /// Runs on the UI thread, so it does not allocate or call a native side.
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

    pub(crate) fn is_closed(&self) -> bool {
        self.lock().closed
    }

    /// The callers parked on this bridge. A caller counted here holds the lock or waits on
    /// `answered`.
    #[cfg(test)]
    pub(crate) fn parked_callers(&self) -> usize {
        self.shared.parked.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// What [`MAX_PENDING_CALLS`](super::MAX_PENDING_CALLS) counts.
    #[cfg(test)]
    pub(crate) fn pending_calls(&self) -> usize {
        self.lock().pending.len()
    }
}

impl WeakBridge {
    /// Whether this is a handle of `bridge`. The address stays taken while the handle exists.
    pub(crate) fn is(&self, bridge: &PluginBridge) -> bool {
        std::ptr::eq(self.0.as_ptr(), Arc::as_ptr(&bridge.shared))
    }
}

/// Lets go of the lock, then tells the native side to stop the call `id`.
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
