//! The S6 sequence: ten spinner steps, thirty times. Each step changes a few pixels, so the GPU
//! time shows what partial redraw saves.
//!
//! A ticker counts the steps on the spinner's own grid of the frame clock, so it asks for no extra
//! frame. The host sends at most one report a second, so a run has far fewer samples than steps.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use framebind_core::{FrameReport, Signal, Ticker, frame_time, ticker, warn};

use super::REPORT_LAG_FRAMES;

/// The steps in one turn of the spinner.
const SPINNER_STEPS: u32 = 10;
pub(super) const SEQUENCE_TURNS: u32 = 30;
pub(super) const SEQUENCE_STEPS: u32 = SPINNER_STEPS * SEQUENCE_TURNS;
/// One spinner step in ns. A copy of the private `SPIN_MS / DOTS` in
/// `framebind-widgets/src/progress.rs`. `the_spinner_run_draws_three_hundred_steps` fails when the
/// two differ.
const SPINNER_STEP_NS: i64 = 125_000_000;

/// What a sequence measured, from the reports that arrived while it ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SequenceResult {
    pub(crate) frames: u32,
    /// The median GPU time. `None` when no report held one.
    pub(crate) gpu_median_ns: Option<u64>,
    /// The 90th percentile of the same times.
    pub(crate) p90_ns: Option<u64>,
    /// The redrawn pixels of the reported frames, added up.
    pub(crate) damage_pixels: u64,
}

/// The line the run is logged as, with `--` for a missing time.
impl fmt::Display for SequenceResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sequence scene=6 frames={} gpu_median_ns=", self.frames)?;
        write_time(f, self.gpu_median_ns)?;
        f.write_str(" p90_ns=")?;
        write_time(f, self.p90_ns)?;
        write!(f, " damage_pixels={}", self.damage_pixels)
    }
}

fn write_time(f: &mut fmt::Formatter<'_>, ns: Option<u64>) -> fmt::Result {
    match ns {
        Some(n) => write!(f, "{n}"),
        None => f.write_str("--"),
    }
}

/// The value at the nearest rank of `percent` in `sorted`. The median of an even count is the lower
/// of the two middle values.
fn nearest_rank(sorted: &[u64], percent: usize) -> Option<u64> {
    let rank = (percent * sorted.len()).div_ceil(100);
    sorted.get(rank.max(1) - 1).copied()
}

struct Samples {
    steps: u32,
    /// The last report taken, or the baseline from before the run.
    seen: Option<FrameReport>,
    gpu_ns: Vec<u64>,
    damage_pixels: u64,
}

impl Samples {
    fn new() -> Samples {
        Samples {
            steps: 0,
            seen: None,
            gpu_ns: Vec::with_capacity(SEQUENCE_STEPS as usize),
            damage_pixels: 0,
        }
    }

    /// Counts a step and takes `report` if it is new. The first [`REPORT_LAG_FRAMES`] steps can
    /// still see reports from before the run, so they only set the baseline.
    fn step(&mut self, report: Option<FrameReport>) {
        self.steps += 1;
        if self.steps < REPORT_LAG_FRAMES {
            return;
        }
        if self.steps == REPORT_LAG_FRAMES {
            self.seen = report;
            return;
        }
        if report == self.seen {
            return;
        }
        self.seen = report;
        let Some(r) = report else { return };
        if let Some(gpu) = r.gpu_ns {
            self.gpu_ns.push(gpu);
        }
        self.damage_pixels = self
            .damage_pixels
            .saturating_add(r.damage_pixels.unwrap_or(0));
    }

    fn finish(&mut self) -> SequenceResult {
        self.gpu_ns.sort_unstable();
        SequenceResult {
            frames: self.steps,
            gpu_median_ns: nearest_rank(&self.gpu_ns, 50),
            p90_ns: nearest_rank(&self.gpu_ns, 90),
            damage_pixels: self.damage_pixels,
        }
    }
}

/// The frame time of the first grid line after `t`.
fn next_step_ns(t: i64) -> i64 {
    (t.div_euclid(SPINNER_STEP_NS) + 1).saturating_mul(SPINNER_STEP_NS)
}

/// A stopped ticker that counts [`SEQUENCE_STEPS`] steps and then gives `on_done` the result. Its
/// first call only finds the grid.
pub(crate) fn new_sequence(
    report: Signal<Option<FrameReport>>,
    on_done: impl Fn(SequenceResult) + 'static,
) -> Ticker {
    let me: Rc<Cell<Option<Ticker>>> = Rc::default();
    let handle = Rc::clone(&me);
    let now = frame_time();
    let mut samples = Samples::new();
    let mut on_grid = false;
    let counter = ticker(move |_| {
        if on_grid {
            samples.step(report.get_untracked());
            if samples.steps == SEQUENCE_STEPS {
                on_done(samples.finish());
                return false;
            }
        }
        on_grid = true;
        if let Some(me) = handle.get() {
            me.sleep_until(next_step_ns(now.get_untracked()));
        }
        true
    });
    me.set(Some(counter));
    counter
}

/// Logs the numbers as warnings, the only way for an app to reach the host's log.
pub(super) fn log_result(result: SequenceResult) {
    warn("SequenceFrames", u64::from(result.frames));
    if let (Some(median), Some(p90)) = (result.gpu_median_ns, result.p90_ns) {
        warn("SequenceGpuMedianNs", median);
        warn("SequenceGpuP90Ns", p90);
    }
    warn("SequenceDamagePixels", result.damage_pixels);
}
