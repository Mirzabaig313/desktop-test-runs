//! Rolling frame statistics: the last [`WINDOW`] frames.

use std::collections::VecDeque;

/// Number of frames the window keeps.
pub const WINDOW: usize = 120;

/// Whether the host logs its `frames=` line (frame counts and times, never text): always in a
/// build with debug assertions (a debug APK), and in a release build only when
/// `FRAME_STATS_PROPERTY` reads exactly `1` (`property` is its value, empty when unset).
pub fn frame_stats_logged(debug_build: bool, property: &[u8]) -> bool {
    debug_build || property == b"1"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub frames: u32,
    pub ui_avg_us: u32,
    pub ui_p99_us: u32,
    pub render_avg_us: u32,
    pub render_p99_us: u32,
}

/// Per-frame UI build time and backend record-and-submit time, in µs.
#[derive(Default)]
pub struct StatsWindow {
    samples: VecDeque<(u32, u32)>,
}

impl StatsWindow {
    pub fn record(&mut self, ui_us: u32, render_us: u32) {
        if self.samples.len() == WINDOW {
            self.samples.pop_front();
        }
        self.samples.push_back((ui_us, render_us));
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    pub fn summary(&self) -> Option<Summary> {
        if self.samples.is_empty() {
            return None;
        }
        let (ui_avg_us, ui_p99_us) = avg_p99(self.samples.iter().map(|s| s.0));
        let (render_avg_us, render_p99_us) = avg_p99(self.samples.iter().map(|s| s.1));
        Some(Summary {
            frames: u32::try_from(self.samples.len()).unwrap_or(u32::MAX),
            ui_avg_us,
            ui_p99_us,
            render_avg_us,
            render_p99_us,
        })
    }
}

/// Mean (rounded down) and nearest-rank 99th percentile of a non-empty series.
fn avg_p99(values: impl Iterator<Item = u32>) -> (u32, u32) {
    let mut sorted: Vec<u32> = values.collect();
    sorted.sort_unstable();
    let n = sorted.len();
    let sum: u64 = sorted.iter().map(|&v| u64::from(v)).sum();
    let avg = u32::try_from(sum / n as u64).unwrap_or(u32::MAX);
    let rank = (n * 99).div_ceil(100);
    (avg, sorted[rank.saturating_sub(1)])
}

#[cfg(test)]
mod tests;
