//! Pointer velocity from event samples.

use std::collections::VecDeque;

/// Only samples at most this much older than the newest one count.
const WINDOW_NS: i64 = 100_000_000;
/// Bounds the buffer for a stream whose times do not advance. A 240 Hz screen gives 25 samples in
/// the window.
const MAX_SAMPLES: usize = 64;
/// A release this long after the newest sample means the pointer had stopped, as in Android's
/// `VelocityTracker`.
const STOPPED_NS: i64 = 40_000_000;

/// The last 100 ms of `(time, x, y)` samples of one pointer. Times are the events' own.
#[derive(Default)]
pub(crate) struct VelocityTracker {
    samples: VecDeque<(i64, f32, f32)>,
}

impl VelocityTracker {
    pub fn clear(&mut self) {
        self.samples.clear();
    }

    /// Adds a sample if it is finite. A time before the newest sample's starts again from this one.
    pub fn add(&mut self, time_ns: i64, x: f32, y: f32) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        if self.samples.back().is_some_and(|&(t, _, _)| time_ns < t) {
            self.samples.clear();
        }
        if self.samples.len() == MAX_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back((time_ns, x, y));
        let oldest = time_ns.saturating_sub(WINDOW_NS);
        while self.samples.front().is_some_and(|&(t, _, _)| t < oldest) {
            self.samples.pop_front();
        }
    }

    /// The velocity for a release at `up_ns`, or 0 when the pointer had stopped before it lifted.
    /// The `Up` position is not a sample: it repeats the last move and would lower the slope.
    pub fn release_velocity(&self, up_ns: i64) -> (f32, f32) {
        match self.samples.back() {
            Some(&(t, _, _)) if up_ns.saturating_sub(t) <= STOPPED_NS => self.velocity(),
            _ => (0.0, 0.0),
        }
    }

    /// The least-squares slope of each coordinate over time, in units per second. 0 with fewer than
    /// 2 samples or when they all have the same time.
    pub fn velocity(&self) -> (f32, f32) {
        let Some(&(newest, _, _)) = self.samples.back() else {
            return (0.0, 0.0);
        };
        let n = self.samples.len() as f64;
        if n < 2.0 {
            return (0.0, 0.0);
        }
        // In `f64`, so that times near `i64::MAX` and coordinates near `f32::MAX` stay finite.
        let secs = |t: i64| -((newest - t) as f64) / 1e9;
        let (mut st, mut sx, mut sy) = (0.0, 0.0, 0.0);
        for &(t, x, y) in &self.samples {
            st += secs(t);
            sx += f64::from(x);
            sy += f64::from(y);
        }
        let (mt, mx, my) = (st / n, sx / n, sy / n);
        let (mut stt, mut stx, mut sty) = (0.0, 0.0, 0.0);
        for &(t, x, y) in &self.samples {
            let dt = secs(t) - mt;
            stt += dt * dt;
            stx += dt * (f64::from(x) - mx);
            sty += dt * (f64::from(y) - my);
        }
        if stt <= 0.0 {
            return (0.0, 0.0);
        }
        (finite_f32(stx / stt), finite_f32(sty / stt))
    }
}

/// `v` clamped to ±`f32::MAX`, or 0 for NaN.
fn finite_f32(v: f64) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
    }
}

#[cfg(test)]
mod tests;
