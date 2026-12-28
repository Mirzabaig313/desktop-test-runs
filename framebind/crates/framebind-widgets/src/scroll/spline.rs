//! Android's fling (`SplineOverScroller`), so that a list scrolls as far and as long as a platform
//! one.

use std::sync::OnceLock;

const FLING_FRICTION: f64 = 0.015;
const INFLEXION: f64 = 0.35;
const GRAVITY_EARTH: f64 = 9.806_65;
/// P1 is the start tension times the inflexion, and P2 is 1 - the end tension times (1 -
/// inflexion).
const START_TENSION: f32 = 0.5;
const END_TENSION: f32 = 1.0;
const P1: f32 = START_TENSION * INFLEXION as f32;
const P2: f32 = 1.0 - END_TENSION * (1.0 - INFLEXION as f32);
const SPLINE_SAMPLES: usize = 100;

/// About 2.3582.
fn deceleration_rate() -> f64 {
    0.78_f64.ln() / 0.9_f64.ln()
}

/// Android's physical coefficient, divided by the density. Speeds and distances are in dp as well,
/// so a fling is the same at every density.
fn physical_coeff_dp() -> f64 {
    GRAVITY_EARTH * 39.37 * 160.0 * 0.84
}

/// How far a fling released at `speed` dp/s goes, in dp, and how long it takes, in ms:
/// `getSplineFlingDistance` and `getSplineFlingDuration`, without rounding to whole ms.
pub(super) fn fling_extent(speed: f32) -> (f32, f32) {
    let k = FLING_FRICTION * physical_coeff_dp();
    let l = (INFLEXION * f64::from(speed.abs()) / k).ln();
    let rate = deceleration_rate();
    let duration_ms = 1_000.0 * (l / (rate - 1.0)).exp();
    let distance = k * (rate / (rate - 1.0) * l).exp();
    (distance as f32, duration_ms as f32)
}

/// The share of the distance covered at each hundredth of the duration. Computed as Android's
/// static initialiser of `SPLINE_POSITION` does, in `f32`.
fn spline_positions() -> &'static [f32; SPLINE_SAMPLES + 1] {
    static TABLE: OnceLock<[f32; SPLINE_SAMPLES + 1]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = [0.0_f32; SPLINE_SAMPLES + 1];
        let mut x_min = 0.0_f32;
        for (i, slot) in table.iter_mut().take(SPLINE_SAMPLES).enumerate() {
            let alpha = i as f32 / SPLINE_SAMPLES as f32;
            let mut x_max = 1.0_f32;
            let (mut x, mut coef);
            // Converges in about 17 halvings.
            let mut halvings = 0;
            loop {
                x = x_min + (x_max - x_min) / 2.0;
                coef = 3.0 * x * (1.0 - x);
                let tx = coef * ((1.0 - x) * P1 + x * P2) + x * x * x;
                halvings += 1;
                if (tx - alpha).abs() < 1e-5 || halvings > 64 {
                    break;
                }
                if tx > alpha {
                    x_max = x;
                } else {
                    x_min = x;
                }
            }
            *slot = coef * ((1.0 - x) * START_TENSION + x) + x * x * x;
        }
        table[SPLINE_SAMPLES] = 1.0;
        table
    })
}

/// The share of the distance covered at `t`, a share of the duration, and the slope there.
pub(super) fn spline(t: f32) -> (f32, f32) {
    let table = spline_positions();
    let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
    let n = SPLINE_SAMPLES as f32;
    let index = (n * t) as usize;
    if index >= SPLINE_SAMPLES {
        return (1.0, 0.0);
    }
    let t_inf = index as f32 / n;
    let slope = (table[index + 1] - table[index]) * n;
    (table[index] + (t - t_inf) * slope, slope)
}

/// The inverse of [`spline`]: the share of the duration at which the share `p` of the distance is
/// covered, and the slope there.
pub(super) fn spline_time_at(p: f32) -> (f32, f32) {
    let table = spline_positions();
    let p = if p.is_nan() { 0.0 } else { p.clamp(0.0, 1.0) };
    let n = SPLINE_SAMPLES as f32;
    let k = table
        .partition_point(|&q| q <= p)
        .saturating_sub(1)
        .min(SPLINE_SAMPLES - 1);
    let width = table[k + 1] - table[k];
    let within = if width > 0.0 {
        // table[0] is slightly above 0, so p = 0 would give a negative share.
        ((p - table[k]) / width).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((k as f32 + within) / n, width * n)
}
