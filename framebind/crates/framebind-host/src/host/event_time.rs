//! Checks the times of platform events: they move forward, except after a clock reset.

/// A larger step back is a clock reset. The app's own clock has the same limit.
const TOUCH_RESET_BACK_NS: i64 = 10_000_000_000;

/// The time to use for an event at `time_ns` after one at `last_ns`. A small step back keeps
/// `last_ns`. A large one is taken as a new base, so that one bad event (`i64::MAX`) cannot pin all
/// later ones to its time. A time that is not positive keeps `last_ns`.
pub fn touch_time(last_ns: i64, time_ns: i64) -> i64 {
    if time_ns <= 0 {
        return last_ns;
    }
    match time_ns.saturating_sub(last_ns) {
        back if back < -TOUCH_RESET_BACK_NS => time_ns,
        back if back < 0 => last_ns,
        _ => time_ns,
    }
}

/// How long before the last frame an `Up` may be and still start a fling from its own time: one
/// frame at 10 Hz. A frame can be drawn before the `Up` is handled.
pub const MAX_RELEASE_BEFORE_FRAME_NS: i64 = 100_000_000;
/// How long after the last frame an `Up` may be and still start a fling from its own time. A drag
/// draws frames, so a later one is a slow release.
pub const MAX_RELEASE_AFTER_FRAME_NS: i64 = 500_000_000;

/// The time from which a platform fling counts: that of its `Up` if it is close enough to the last
/// frame, else 0, and the fling starts when it is handled.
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
