//! The parts of the vsync callback that need no platform call, so tests run them everywhere: a
//! frame's wanted present time, and which posted callback is current. The NDK calls are in
//! `jni_exports::choreographer`.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

/// 50 ms, a 20 Hz refresh. A longer gap between two timelines is not a refresh period.
pub(crate) const MAX_PERIOD_NS: i64 = 50_000_000;

/// The present time to ask for, from the choreographer's frame timelines. `expected_ns(i)` is the
/// expected presentation time of timeline `i` in ns on the monotonic clock.
///
/// This is `E - P/2`, `E` being the preferred timeline's time and `P` the gap to the next one.
/// SurfaceFlinger holds a buffer until the first composition after its wanted time, so one that
/// asks for exactly `E` would show a refresh late.
///
/// `None` without a next timeline, and when the times do not increase or are more than
/// [`MAX_PERIOD_NS`] apart.
pub(crate) fn desired_present_ns(
    timeline_count: usize,
    preferred: usize,
    expected_ns: impl Fn(usize) -> i64,
) -> Option<u64> {
    let next = preferred
        .checked_add(1)
        .filter(|&next| next < timeline_count)?;
    let expected = expected_ns(preferred);
    let period = expected_ns(next).checked_sub(expected)?;
    if period <= 0 || period > MAX_PERIOD_NS {
        return None;
    }
    let desired = expected.checked_sub(period / 2).filter(|&ns| ns > 0)?;
    u64::try_from(desired).ok()
}

/// What an arrived vsync callback did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameRun {
    /// Cancelled, or the slot is closed. The activity does not wait for it.
    Stale,
    Called,
    /// It was current but could not call `doFrame`: no `JNIEnv`, a pending Java exception, the
    /// target gone, or a panic.
    NotCalled,
}

impl FrameRun {
    /// The activity still waits for its frame and will not post again itself.
    pub(crate) fn needs_repost(self) -> bool {
        matches!(self, FrameRun::NotCalled)
    }
}

/// What the caller of [`VsyncSlot::begin_post`] has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PostOutcome {
    /// Post one callback now.
    Posted,
    /// Nothing: a callback is already waiting.
    Pending,
    /// Nothing: the host was destroyed.
    Closed,
}

/// Which posted callback is current, and the present time kept for its frame.
///
/// A posted callback cannot be removed, so a cancelled one still arrives. Posts are numbered and
/// arrive in the order they were posted, so the n-th arrival is the n-th post's, and it is stale
/// when its number is not `live`. Atomics let the host and the callback share the slot without a
/// lock.
#[derive(Debug, Default)]
pub(crate) struct VsyncSlot {
    posted: AtomicU64,
    arrived: AtomicU64,
    /// The number of the current post, or 0.
    live: AtomicU64,
    closed: AtomicBool,
    /// The frame the present time is kept for.
    kept_frame_ns: AtomicI64,
    /// 0 for none.
    kept_present_ns: AtomicU64,
}

impl VsyncSlot {
    /// Counts a post. The caller posts one callback exactly when this returns
    /// [`PostOutcome::Posted`].
    pub(crate) fn begin_post(&self) -> PostOutcome {
        if self.closed.load(Ordering::SeqCst) {
            return PostOutcome::Closed;
        }
        if self.live.load(Ordering::SeqCst) != 0 {
            return PostOutcome::Pending;
        }
        let number = self.posted.fetch_add(1, Ordering::SeqCst) + 1;
        self.live.store(number, Ordering::SeqCst);
        PostOutcome::Posted
    }

    /// The posted callback still arrives and does nothing.
    pub(crate) fn cancel(&self) {
        self.live.store(0, Ordering::SeqCst);
    }

    /// No callback counts and none is posted from here on.
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.live.store(0, Ordering::SeqCst);
        self.kept_present_ns.store(0, Ordering::SeqCst);
    }

    /// True when the arrived callback is the current one. Call it once per callback, as each
    /// arrival counts.
    pub(crate) fn arrive(&self) -> bool {
        let number = self.arrived.fetch_add(1, Ordering::SeqCst) + 1;
        self.live
            .compare_exchange(number, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    /// Replaces any kept time. `None` and 0 keep none.
    pub(crate) fn keep(&self, frame_time_ns: i64, desired_ns: Option<u64>) {
        self.kept_frame_ns.store(frame_time_ns, Ordering::SeqCst);
        self.kept_present_ns
            .store(desired_ns.unwrap_or(0), Ordering::SeqCst);
    }

    /// The time kept for the frame at `frame_time_ns`. Clears the kept time in any case, so no
    /// later frame gets it.
    pub(crate) fn take_for(&self, frame_time_ns: i64) -> Option<u64> {
        let desired = self.kept_present_ns.swap(0, Ordering::SeqCst);
        (desired != 0 && self.kept_frame_ns.load(Ordering::SeqCst) == frame_time_ns)
            .then_some(desired)
    }
}

#[cfg(test)]
mod tests;
