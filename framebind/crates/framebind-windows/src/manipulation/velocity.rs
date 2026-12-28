//! The release velocity of a touchpad's scroll.

use super::VELOCITY_WINDOW_NS;

/// One move per tick, so 100 ms hold about 6 to 24.
pub(crate) const MAX_VELOCITY_SAMPLES: usize = 32;

/// The newest moves, each with its time in ns and its delta in px.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Velocity {
    moves: [(i64, f32, f32); MAX_VELOCITY_SAMPLES],
    next: usize,
    len: usize,
}

impl Default for Velocity {
    fn default() -> Velocity {
        Velocity {
            moves: [(0, 0.0, 0.0); MAX_VELOCITY_SAMPLES],
            next: 0,
            len: 0,
        }
    }
}

impl Velocity {
    /// Replaces the oldest move when there is no room.
    pub(crate) fn add(&mut self, time_ns: i64, dx_px: f32, dy_px: f32) {
        self.moves[self.next] = (time_ns, dx_px, dy_px);
        self.next = (self.next + 1) % MAX_VELOCITY_SAMPLES;
        self.len = (self.len + 1).min(MAX_VELOCITY_SAMPLES);
    }

    /// The velocity in px/s (x, y) over the window that ends at `now_ns`. Zero with fewer than two
    /// moves in it, as when the fingers rested before they lifted.
    pub(crate) fn at(&self, now_ns: i64) -> [f32; 2] {
        let from = now_ns.saturating_sub(VELOCITY_WINDOW_NS);
        let mut newest: Option<i64> = None;
        let mut oldest: Option<(i64, f32, f32)> = None;
        let mut sum = [0.0_f32; 2];
        for &(time_ns, dx_px, dy_px) in self.newest_first() {
            if time_ns < from || time_ns > now_ns {
                break;
            }
            newest.get_or_insert(time_ns);
            sum[0] += dx_px;
            sum[1] += dy_px;
            oldest = Some((time_ns, dx_px, dy_px));
        }
        let (Some(newest), Some((oldest_ns, oldest_dx, oldest_dy))) = (newest, oldest) else {
            return [0.0; 2];
        };
        let span_ns = newest - oldest_ns;
        if span_ns <= 0 {
            return [0.0; 2];
        }
        // The oldest move happened before the span begins.
        let seconds = span_ns as f32 / 1e9;
        let velocity = [
            (sum[0] - oldest_dx) / seconds,
            (sum[1] - oldest_dy) / seconds,
        ];
        if velocity.iter().all(|v| v.is_finite()) {
            velocity
        } else {
            [0.0; 2]
        }
    }

    fn newest_first(&self) -> impl Iterator<Item = &(i64, f32, f32)> {
        (1..=self.len).map(move |back| {
            &self.moves[(self.next + MAX_VELOCITY_SAMPLES - back) % MAX_VELOCITY_SAMPLES]
        })
    }
}
