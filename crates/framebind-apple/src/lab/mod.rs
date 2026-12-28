//! A lab run: a start with a lab value counts its frames and logs them with the process's CPU time
//! and memory, so that a release build can be measured with nobody at the device.
//!
//! The shell ticks every few seconds. Each tick logs one line, and on [`LabScreen::ListFlings`] it
//! also flings the page. The counts grow from the start, so two lines give what happened between.

use framebind_host::LabScreen;

mod usage;

pub(crate) use usage::Usage;

/// How many flings a run on [`LabScreen::ListFlings`] makes, one per tick.
pub(crate) const FLINGS: u32 = 10;

/// The release speed of each fling, the one `scripts/compare.sh` uses on Android.
pub(crate) const FLING_DP_PER_S: f32 = 4_000.0;

/// One and a half refreshes at 120 Hz. A longer gap between two frames missed a refresh.
const LATE_AT_120_HZ_NS: i64 = 12_500_000;

/// The same at 60 Hz.
const LATE_AT_60_HZ_NS: i64 = 25_000_000;

const NS_PER_US: i64 = 1_000;
const NS_PER_MS: i64 = 1_000_000;

pub(crate) struct LabRun {
    flings_left: u32,
    flings: u32,
    first_line_ns: Option<i64>,
    /// The time of the last frame if it wanted another. Otherwise the app rests, and the time to
    /// the next one is no gap.
    last_wanted_ns: Option<i64>,
    longest_ns: i64,
    late_at_120_hz: u64,
    late_at_60_hz: u64,
}

impl LabRun {
    /// `None` is a start on the app's own root.
    pub(crate) fn new(screen: Option<LabScreen>) -> LabRun {
        LabRun {
            flings_left: if screen == Some(LabScreen::ListFlings) {
                FLINGS
            } else {
                0
            },
            flings: 0,
            first_line_ns: None,
            last_wanted_ns: None,
            longest_ns: 0,
            late_at_120_hz: 0,
            late_at_60_hz: 0,
        }
    }

    /// Counts a frame at `now_ns` on the frame clock. Allocates nothing.
    pub(crate) fn frame(&mut self, now_ns: i64, wanted: bool) {
        if let Some(before) = self.last_wanted_ns {
            let gap = now_ns.saturating_sub(before);
            self.longest_ns = self.longest_ns.max(gap);
            self.late_at_120_hz += u64::from(gap > LATE_AT_120_HZ_NS);
            self.late_at_60_hz += u64::from(gap > LATE_AT_60_HZ_NS);
        }
        self.last_wanted_ns = wanted.then_some(now_ns);
    }

    /// The frames stop because the app is hidden or has no layer, which is no gap. Allocates
    /// nothing.
    pub(crate) fn rest(&mut self) {
        self.last_wanted_ns = None;
    }

    /// The lab line, with fixed keys and numbers only. `at_ms` counts from the first line, and
    /// `longest_us` is the longest gap since the last line. `footprint_bytes` is the memory now.
    /// The rest counts from the start. A reading the system refused is -1.
    pub(crate) fn line(&mut self, time_ns: i64, frames: u64, usage: Usage) -> String {
        let first = *self.first_line_ns.get_or_insert(time_ns);
        let longest_ns = std::mem::take(&mut self.longest_ns);
        let read = |value: Option<u64>| value.map_or(-1, |n| i64::try_from(n).unwrap_or(i64::MAX));
        format!(
            "lab at_ms={} cpu_us={} footprint_bytes={} frames={frames} longest_us={} \
             over_12500us={} over_25000us={} flings={}",
            time_ns.saturating_sub(first) / NS_PER_MS,
            read(usage.cpu_us),
            read(usage.footprint_bytes),
            longest_ns / NS_PER_US,
            self.late_at_120_hz,
            self.late_at_60_hz,
            self.flings,
        )
    }

    /// Whether a fling is still to be made. It then counts as made.
    pub(crate) fn take_fling(&mut self) -> bool {
        let Some(left) = self.flings_left.checked_sub(1) else {
            return false;
        };
        self.flings_left = left;
        self.flings += 1;
        true
    }
}

#[cfg(test)]
mod tests;
