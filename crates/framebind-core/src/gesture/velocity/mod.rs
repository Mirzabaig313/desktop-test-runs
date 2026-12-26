//! Pointer velocity from event samples.

use std::collections::VecDeque;

/// Samples older than this, before the newest one, are not used.
const WINDOW_NS: i64 = 100_000_000;
/// At most this many samples are kept (a 240 Hz touch screen gives 25 in the window); a stream
/// whose times do not advance cannot grow the buffer.
const MAX_SAMPLES: usize = 64;
/// A release this long after the newest sample means the pointer had stopped: no velocity
/// (AOSP's `VelocityTracker` uses the same horizon).
const STOPPED_NS: i64 = 40_000_000;

/// The last 100 ms of `(time, x, y)` samples of one pointer. Times are the events' own
/// ([`PointerEvent::time_ns`](crate::PointerEvent::time_ns)), never the wall clock.
#[derive(Default)]
pub(crate) struct VelocityTracker {
    samples: VecDeque<(i64, f32, f32)>,
}

impl VelocityTracker {
    pub fn clear(&mut self) {
        self.samples.clear();
    }

    /// Adds a sample (finite coordinates only). A time earlier than the newest sample's starts
    /// again from this one: a clock that went back says nothing about speed.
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

    /// The velocity at a release at `up_ns` (the `Up` position itself is not a sample: it
    /// repeats the last move and would drag the slope down). 0 when the newest sample is more
    /// than 40 ms older than the release: the pointer stopped before it lifted.
    pub fn release_velocity(&self, up_ns: i64) -> (f32, f32) {
        match self.samples.back() {
            Some(&(t, _, _)) if up_ns.saturating_sub(t) <= STOPPED_NS => self.velocity(),
            _ => (0.0, 0.0),
        }
    }

    /// The velocity in coordinate units per second: the least-squares slope of each coordinate
    /// over time. 0 with fewer than 2 samples or when they all share one time.
    pub fn velocity(&self) -> (f32, f32) {
        let Some(&(newest, _, _)) = self.samples.back() else {
            return (0.0, 0.0);
        };
        let n = self.samples.len() as f64;
        if n < 2.0 {
            return (0.0, 0.0);
        }
        // Seconds before the newest sample, in f64: ns times near i64::MAX and coordinates
        // near f32::MAX stay exact enough and finite.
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

/// `v` as an `f32`, clamped to ±`f32::MAX` so a huge slope does not become infinite.
fn finite_f32(v: f64) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
    }
}

#[cfg(test)]
mod tests;
