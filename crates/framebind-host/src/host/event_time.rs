//! The time rule for event times from the platform side: they move forwards, and a clock reset or a
//! broken clock starts a new base.

/// A touch time step back further than this is a clock reset (the app's Clock rule).
const TOUCH_RESET_BACK_NS: i64 = 10_000_000_000;
/// A touch time step ahead further than this (a day) is a broken clock (the app's Clock rule).
const TOUCH_RESET_AHEAD_NS: i64 = 86_400_000_000_000;

/// The time a touch at `time_ns` is sent with, after one sent at `last_ns`. Times move
/// forwards: a small step back keeps `last_ns`. As in the app's Clock, a jump of more than a
/// day ahead or more than 10 s back is not a step but a new base, and is taken as it is, so
/// one poisoned event (`i64::MAX`, say) cannot pin every later touch to its time. A time that
/// is not positive is no event time and keeps `last_ns`.
pub fn touch_time(last_ns: i64, time_ns: i64) -> i64 {
    if time_ns <= 0 {
        return last_ns;
    }
    match time_ns.saturating_sub(last_ns) {
        // A clock reset: the new base.
        back if back < -TOUCH_RESET_BACK_NS => time_ns,
        // Jitter: the last time.
        back if back < 0 => last_ns,
        // A broken clock: the new base, which the next real time resets again.
        ahead if ahead > TOUCH_RESET_AHEAD_NS => time_ns,
        _ => time_ns,
    }
}

/// How far before the last frame's time a finger's `Up` may be and still start a platform
/// fling from it: one frame at 10 Hz. An `Up` that ends a drag comes after the drag's last
/// frame, or a few ms before it when the frame was drawn before the `Up` was handled.
pub const MAX_RELEASE_BEFORE_FRAME_NS: i64 = 100_000_000;
/// How far after the last frame's time a finger's `Up` may be and still start a platform
/// fling from it. A drag draws a frame for its moves, so an `Up` that flings comes within a
/// few frames of the last one; a later one is a slow release, which starts no fling from its
/// own time.
pub const MAX_RELEASE_AFTER_FRAME_NS: i64 = 500_000_000;

/// The time a platform fling started by the `Up` at `release_ns` counts from, checked against
/// `last_frame_ns` (both on the event clock, `CLOCK_MONOTONIC`): the `Up`'s time when it is
/// within [`MAX_RELEASE_BEFORE_FRAME_NS`] before and [`MAX_RELEASE_AFTER_FRAME_NS`] after that
/// frame, else 0 (no time: Kotlin starts the fling when it handles the request, as before).
/// 0 too without an `Up` or before any frame.
pub(super) fn fling_release_time(release_ns: i64, last_frame_ns: i64) -> i64 {
    if release_ns <= 0 || last_frame_ns <= 0 {
        return 0;
    }
    let from = last_frame_ns.saturating_sub(MAX_RELEASE_BEFORE_FRAME_NS);
    let to = last_frame_ns.saturating_add(MAX_RELEASE_AFTER_FRAME_NS);
    if (from..=to).contains(&release_ns) {
        release_ns
    } else {
        0
    }
}
