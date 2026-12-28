//! UIKit's normal deceleration: the speed is multiplied by 0.998 every millisecond. A fling
//! released at `v0` dp/s covers `v0 / 1000 / -ln(0.998)` dp, about half of `v0`.

/// The share of the speed left after each millisecond.
const RATE_PER_MS: f64 = 0.998;

/// Negative.
fn ln_rate() -> f64 {
    RATE_PER_MS.ln()
}

/// The distance in dp that a speed of `v0` dp/s covers until it ends.
fn total_distance(v0: f64) -> f64 {
    v0 / 1_000.0 / -ln_rate()
}

fn speed(v0_dp: f32) -> f64 {
    if v0_dp.is_finite() {
        f64::from(v0_dp.abs())
    } else {
        0.0
    }
}

/// How far a fling released at `v0_dp` dp/s has gone after `elapsed_ms`, in dp. The sign of the
/// speed is ignored.
pub(super) fn decay_offset(v0_dp: f32, elapsed_ms: f32) -> f32 {
    let elapsed = if elapsed_ms.is_nan() {
        0.0
    } else {
        f64::from(elapsed_ms.max(0.0))
    };
    let left = (elapsed * ln_rate()).exp();
    (total_distance(speed(v0_dp)) * (1.0 - left)) as f32
}

/// How long a fling released at `v0_dp` dp/s takes to slow down to `stop_dp` dp/s.
pub(super) fn decay_duration_ms(v0_dp: f32, stop_dp: f32) -> f32 {
    let (v0, stop) = (speed(v0_dp), speed(stop_dp));
    if v0 <= stop || stop <= 0.0 {
        return 0.0;
    }
    ((stop / v0).ln() / ln_rate()) as f32
}

/// The inverse of [`decay_offset`]: the time in ms at which the fling has gone `distance_dp`, and
/// its speed then in dp/s. A distance past the end counts as just short of it.
pub(super) fn decay_time_at(v0_dp: f32, distance_dp: f32) -> (f32, f32) {
    let v0 = speed(v0_dp);
    let total = total_distance(v0);
    let share = if total > 0.0 && distance_dp.is_finite() {
        (f64::from(distance_dp.max(0.0)) / total).min(1.0)
    } else {
        0.0
    };
    // The share of the speed left equals the share of the distance left.
    let left = (1.0 - share).max(f64::MIN_POSITIVE);
    ((left.ln() / ln_rate()) as f32, (v0 * left) as f32)
}
