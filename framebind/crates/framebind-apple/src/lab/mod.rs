//! A lab run: what a start with a lab value (`framebind_host_create_lab`) counts and logs, so a
//! release build's frames, CPU time and memory are read with no person at the device. A host
//! without one keeps nothing and does nothing here.
//!
//! The shell ticks a lab host every few seconds (`framebind_host_lab_tick`). A tick logs one line
//! of numbers ([`LabRun::line`]), and on the screen [`LabScreen::ListFlings`] flings the page
//! once, [`FLINGS`] times in all. The counts grow from the start, so two lines give what
//! happened between them.

use framebind_host::LabScreen;

mod usage;

pub(crate) use usage::Usage;

/// How many flings a run on [`LabScreen::ListFlings`] makes, one a tick.
pub(crate) const FLINGS: u32 = 10;

/// The release speed of each fling, in dp a second: half a phone's height in 100 ms, the swipe
/// `scripts/compare.sh` flings the List page with on Android.
pub(crate) const FLING_DP_PER_S: f32 = 4_000.0;

/// A gap between two frames over one and a half refreshes of a 120 Hz display: a refresh was
/// missed there.
const LATE_AT_120_HZ_NS: i64 = 12_500_000;

/// The same for a 60 Hz display.
const LATE_AT_60_HZ_NS: i64 = 25_000_000;

const NS_PER_US: i64 = 1_000;
const NS_PER_MS: i64 = 1_000_000;

/// The counts of one lab run.
pub(crate) struct LabRun {
    /// The flings still to make.
    flings_left: u32,
    flings: u32,
    /// The time of the first line, which later lines count from.
    first_line_ns: Option<i64>,
    /// The time of the last frame, when it wanted another. After a frame that wanted none the app
    /// rests, and the time to the next one is no gap.
    last_wanted_ns: Option<i64>,
    /// The longest gap since the last line.
    longest_ns: i64,
    late_at_120_hz: u64,
    late_at_60_hz: u64,
}

impl LabRun {
    /// The run of an app started on `screen`, or on its own root for `None`.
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

    /// Counts a frame at `now_ns` on the frame clock (the display link's time), which `wanted`
    /// another or not. Allocates nothing.
    pub(crate) fn frame(&mut self, now_ns: i64, wanted: bool) {
        if let Some(before) = self.last_wanted_ns {
            let gap = now_ns.saturating_sub(before);
            self.longest_ns = self.longest_ns.max(gap);
            self.late_at_120_hz += u64::from(gap > LATE_AT_120_HZ_NS);
            self.late_at_60_hz += u64::from(gap > LATE_AT_60_HZ_NS);
        }
        self.last_wanted_ns = wanted.then_some(now_ns);
    }

    /// The frames stop for a reason that is not the app's (hidden, or no layer): the time to the
    /// next one is no gap. Allocates nothing.
    pub(crate) fn rest(&mut self) {
        self.last_wanted_ns = None;
    }

    /// The lab line at `time_ns`: fixed keys and numbers only. `at_ms` counts from the first line;
    /// `cpu_us` (user and system time of the process), `frames` (handed to the renderer), the two
    /// counts of gaps and `flings` count from the start; `footprint_bytes` is now; `longest_us` is
    /// the longest gap since the last line. A reading the system refused is -1.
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

    /// Whether a fling is still to be made; it then counts as made.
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
