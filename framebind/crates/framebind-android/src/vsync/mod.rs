//! The pure parts of the vsync callback that drives frames on Android 13 and later: the wanted
//! present time of a frame and the guard that tells a current callback from a stale one.
//!
//! On API 33 and later the frame loop posts `AChoreographer_postVsyncCallback` from Rust instead
//! of Java's `Choreographer.postFrameCallback`, so the callback can read the frame timelines
//! and keep a wanted present time for the frame ([`desired_present_ns`]). While a finger is down
//! Java's vsync callback runs the frames and hands its present times over. The NDK calls are in
//! `jni_exports::choreographer`; what is here has no platform call and runs in the host's tests.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

/// The longest gap between two frame timelines that gives a present time: 50 ms, a 20 Hz
/// refresh. The choreographer reports timelines at the current refresh period (8 to 17 ms on a
/// phone); a gap beyond this is not a period, so no time is sent for it.
pub(crate) const MAX_PERIOD_NS: i64 = 50_000_000;

/// The present time to ask for a frame, from the frame timelines the choreographer gave its
/// callback: `timeline_count` of them, `preferred` the index of the preferred one, and
/// `expected_ns(i)` the expected presentation time of timeline `i` in nanoseconds on the
/// monotonic clock.
///
/// It is `E - P/2`: `E` is the preferred timeline's expected time and `P` the gap to the next
/// timeline's. SurfaceFlinger holds a buffer whose wanted time is not before the composition
/// that would show it, so a buffer that asks for exactly `E` waits for the composition after
/// `E`, one refresh late; half a period earlier it is held at the composition before `E` and is
/// shown at `E`. `None` when there is no next timeline, when the preferred index is out of
/// range, when the times do not increase, when the gap is beyond
/// [`MAX_PERIOD_NS`], or when the result would be before the start of the clock.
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

/// What a vsync callback that arrived did.
///
/// The arrival ([`VsyncSlot::arrive`]) clears the slot's current post before the activity's
/// `doFrame` is called, and the activity keeps "a frame is scheduled" until `doFrame` runs. A
/// callback that took the arrival but did not call up leaves the activity waiting for a callback
/// nobody posted, so it posts the next one ([`FrameRun::needs_repost`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameRun {
    /// The callback was not the current one (cancelled, or the slot is closed): the activity
    /// does not wait for it.
    Stale,
    /// The callback called `doFrame`.
    Called,
    /// The callback was current but did not call `doFrame`: the thread had no `JNIEnv`, a Java
    /// exception was pending, the target was gone, or a panic came first.
    NotCalled,
}

impl FrameRun {
    /// Whether the callback posts the vsync callback again, so the next vsync retries the frame.
    pub(crate) fn needs_repost(self) -> bool {
        matches!(self, FrameRun::NotCalled)
    }
}

/// What [`VsyncSlot::begin_post`] decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PostOutcome {
    /// Post one callback now: it is the slot's current one.
    Posted,
    /// A callback is already posted and current; post nothing.
    Pending,
    /// The slot is closed (its host was destroyed); post nothing.
    Closed,
}

/// The state a vsync callback and the host share, on the UI thread: which posted callback is
/// current, and the present time its frame keeps. It holds only atomics, so the host and the
/// callback's `Arc` share it without a lock and without a heap operation per frame.
///
/// A posted `AChoreographer` callback cannot be removed, so a cancel cannot stop it: it still
/// arrives, and the slot tells it from the current one. Each post takes the next number
/// ([`VsyncSlot::begin_post`]), the current post's number is `live`, and the callbacks arrive in
/// the order they were posted, so the n-th arrival is the n-th post's. A cancel or a close
/// clears `live`, and an arrival whose number is not `live` is stale ([`VsyncSlot::arrive`]).
/// If the order ever differed, a stale callback would stand for the current one and the other
/// would be taken as stale: one frame still runs for each post that was not cancelled.
#[derive(Debug, Default)]
pub(crate) struct VsyncSlot {
    /// How many callbacks were posted.
    posted: AtomicU64,
    /// How many posted callbacks have arrived.
    arrived: AtomicU64,
    /// The number of the current post; 0 when none is current.
    live: AtomicU64,
    /// Set by [`VsyncSlot::close`]; no post is made after it.
    closed: std::sync::atomic::AtomicBool,
    /// The frame time of the kept present time, in nanoseconds.
    kept_frame_ns: AtomicI64,
    /// The kept present time, or 0 for none.
    kept_present_ns: AtomicU64,
}

impl VsyncSlot {
    /// Decides whether a callback is posted now, and counts it when it is. The caller posts one
    /// callback exactly when this returns [`PostOutcome::Posted`].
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

    /// The posted callback no longer counts: it still arrives and does nothing. A no-op with none
    /// posted.
    pub(crate) fn cancel(&self) {
        self.live.store(0, Ordering::SeqCst);
    }

    /// Ends the slot: no callback counts and none is posted again, and the kept time goes.
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.live.store(0, Ordering::SeqCst);
        self.kept_present_ns.store(0, Ordering::SeqCst);
    }

    /// A posted callback arrived. True when it is the current one, which then runs the frame;
    /// false for a cancelled or closed one. Each arrival counts, so call it once per callback.
    pub(crate) fn arrive(&self) -> bool {
        let number = self.arrived.fetch_add(1, Ordering::SeqCst) + 1;
        self.live
            .compare_exchange(number, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    /// Keeps `desired_ns`, the present time for the frame at `frame_time_ns`, replacing any
    /// kept time. `None` and 0 keep no time.
    pub(crate) fn keep(&self, frame_time_ns: i64, desired_ns: Option<u64>) {
        self.kept_frame_ns.store(frame_time_ns, Ordering::SeqCst);
        self.kept_present_ns
            .store(desired_ns.unwrap_or(0), Ordering::SeqCst);
    }

    /// The kept present time when the frame at `frame_time_ns` is the one it was kept for, and
    /// no time otherwise. The kept time is cleared either way, so a frame sends the time of its
    /// own vsync or none.
    pub(crate) fn take_for(&self, frame_time_ns: i64) -> Option<u64> {
        let desired = self.kept_present_ns.swap(0, Ordering::SeqCst);
        (desired != 0 && self.kept_frame_ns.load(Ordering::SeqCst) == frame_time_ns)
            .then_some(desired)
    }
}

#[cfg(test)]
mod tests;
