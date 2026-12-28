//! The time that the calls to the notification portal go by, which a test can hold still.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use futures_lite::FutureExt;

use crate::connection::within;

/// The system's time, or one that stands still until a test moves it. Clones share it.
///
/// On a held clock a call is given up on only when the test lets that much time pass, however slow
/// the machine is.
#[derive(Clone, Default)]
pub struct Clock(Option<Arc<Mutex<HeldTime>>>);

struct HeldTime {
    now: Instant,
    waits: Vec<Wait>,
    last_wait: u64,
}

struct Wait {
    number: u64,
    end: Instant,
    holds_removal: bool,
    waker: Waker,
}

impl Clock {
    /// A clock that only [`pass`](Clock::pass) moves.
    pub fn held() -> Clock {
        Clock(Some(Arc::new(Mutex::new(HeldTime {
            now: Instant::now(),
            waits: Vec::new(),
            last_wait: 0,
        }))))
    }

    /// The time on this clock.
    pub fn now(&self) -> Instant {
        self.0
            .as_deref()
            .map_or_else(Instant::now, |time| lock(time).now)
    }

    /// Moves a held clock, and ends the waits that are over then.
    ///
    /// # Panics
    ///
    /// When it is the system's.
    pub fn pass(&self, time: Duration) {
        let mut held = lock(self.0.as_deref().expect("a held clock"));
        held.now += time;
        let now = held.now;
        let over = held.waits.iter().filter(|wait| wait.end <= now);
        let wakers: Vec<Waker> = over.map(|wait| wait.waker.clone()).collect();
        drop(held);
        for waker in wakers {
            waker.wake();
        }
    }

    /// Whether a call has a time limit on this held clock that has not passed.
    pub fn is_limiting(&self) -> bool {
        self.time_until(false).is_some()
    }

    /// How long the removal that is sent next is still held back on this held clock. `None` when
    /// none is.
    pub fn time_until_removal(&self) -> Option<Duration> {
        self.time_until(true)
    }

    /// The end of the nearest wait that has not passed.
    fn time_until(&self, holds_removal: bool) -> Option<Duration> {
        let held = lock(self.0.as_deref()?);
        let waits = held.waits.iter();
        let ends = waits.filter(|wait| wait.holds_removal == holds_removal && wait.end > held.now);
        ends.map(|wait| wait.end - held.now).min()
    }

    /// [`within`] on this clock.
    pub(crate) async fn within<T>(
        &self,
        bound_ms: u32,
        step: impl Future<Output = T>,
    ) -> Option<T> {
        let Some(time) = self.0.as_deref() else {
            return within(bound_ms, step).await;
        };
        let late = async {
            wait(time, bound_ms, false).await;
            None
        };
        async { Some(step.await) }.or(late).await
    }

    /// Holds a removal back for `time_ms`.
    pub(crate) async fn hold_removal(&self, time_ms: u32) {
        match self.0.as_deref() {
            Some(time) => wait(time, time_ms, true).await,
            None => {
                within(time_ms, std::future::pending::<()>()).await;
            }
        }
    }
}

impl fmt::Debug for Clock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Clock")
            .field("is_held", &self.0.is_some())
            .finish()
    }
}

/// Only plain values change under it, so a poisoned one is taken over.
fn lock(time: &Mutex<HeldTime>) -> MutexGuard<'_, HeldTime> {
    time.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn wait(time: &Mutex<HeldTime>, time_ms: u32, holds_removal: bool) {
    let end = lock(time).now + Duration::from_millis(time_ms.into());
    let mut waiting = Waiting { time, number: None };
    std::future::poll_fn(|cx| waiting.poll(end, holds_removal, cx)).await;
}

/// Takes its wait off the clock when it drops, as the wait of a call that was answered does.
struct Waiting<'a> {
    time: &'a Mutex<HeldTime>,
    number: Option<u64>,
}

impl Waiting<'_> {
    fn poll(&mut self, end: Instant, holds_removal: bool, cx: &Context<'_>) -> Poll<()> {
        let mut held = lock(self.time);
        if end <= held.now {
            return Poll::Ready(());
        }
        let waker = cx.waker().clone();
        let known = held
            .waits
            .iter_mut()
            .find(|wait| Some(wait.number) == self.number);
        if let Some(known) = known {
            known.waker = waker;
            return Poll::Pending;
        }
        held.last_wait += 1;
        let number = held.last_wait;
        self.number = Some(number);
        held.waits.push(Wait {
            number,
            end,
            holds_removal,
            waker,
        });
        Poll::Pending
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        lock(self.time)
            .waits
            .retain(|wait| Some(wait.number) != self.number);
    }
}

#[cfg(test)]
mod tests;
