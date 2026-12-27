//! The end of a wait, told from another thread.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};

/// Fired once, from any thread, it ends the wait of the one thread that polls
/// [`fired`](Stop::fired). It stays fired.
#[derive(Default)]
pub(super) struct Stop {
    state: Mutex<StopState>,
}

#[derive(Default)]
struct StopState {
    is_fired: bool,
    /// Wakes the thread where it waits.
    waker: Option<Waker>,
}

impl Stop {
    /// Ends the wait. It waits for nothing.
    pub(super) fn fire(&self) {
        let mut state = self.lock();
        state.is_fired = true;
        let waker = state.waker.take();
        drop(state);
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Whether it was fired.
    pub(super) fn is_fired(&self) -> bool {
        self.lock().is_fired
    }

    /// Ready once it was fired.
    pub(super) async fn fired(&self) {
        std::future::poll_fn(|cx| {
            let mut state = self.lock();
            if state.is_fired {
                return Poll::Ready(());
            }
            let replaced = state.waker.replace(cx.waker().clone());
            drop(state);
            drop(replaced);
            Poll::Pending
        })
        .await;
    }

    /// A poisoned lock is taken over: only moves of plain values run under it.
    fn lock(&self) -> MutexGuard<'_, StopState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
