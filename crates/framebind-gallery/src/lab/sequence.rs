//! The S6 sequence on the lab page: S6's ten spinner steps, run 30 times, and the one line of
//! numbers it keeps. It measures the GPU time and the damage of live frames while S6's spinner
//! steps: each step changes a few pixels, so the GPU time of a frame says what partial redraw
//! saves.
//!
//! The scene's own spinner makes the steps, each at its own deadline (8 a second); the run
//! counts them with a ticker that sleeps to the same grid lines of the frame clock, so it asks
//! for no frame of its own once it has found the grid. The host writes a report at most once a
//! second and each report holds one frame's GPU time, so a run of 300 steps (37.5 s) has about
//! 37 samples, not 300: the median and the 90th percentile are of those, and `damage_pixels` is
//! their sum.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use framebind_core::{FrameReport, Signal, Ticker, frame_time, ticker, warn};

use super::REPORT_LAG_FRAMES;

/// S6's spinner steps in one turn of the sequence: the frames "step 1" to "step 10".
const SPINNER_STEPS: u32 = 10;
/// How many turns the sequence runs.
pub(super) const SEQUENCE_TURNS: u32 = 30;
/// How many spinner steps the sequence runs, and how many frames it names in its line.
pub(super) const SEQUENCE_STEPS: u32 = SPINNER_STEPS * SEQUENCE_TURNS;
/// The spinner's step in ns: its lead dot goes round its 8 dots once a second, on a grid of
/// the frame clock that its ticker sleeps to. A copy of `SPIN_MS / DOTS` in
/// `framebind-widgets/src/progress.rs`, which is private there; if the two differ, the run asks
/// for frames of its own and `the_spinner_run_draws_three_hundred_steps` fails.
const SPINNER_STEP_NS: i64 = 125_000_000;

/// What a finished sequence measured, from the reports that arrived while it ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SequenceResult {
    /// The spinner steps the run counted.
    pub(crate) frames: u32,
    /// The median of the reports' GPU times, in ns; `None` when no report held one.
    pub(crate) gpu_median_ns: Option<u64>,
    /// The 90th percentile of the same times, in ns.
    pub(crate) p90_ns: Option<u64>,
    /// The pixels the reports' frames redrew, added; 0 for a stage that is off.
    pub(crate) damage_pixels: u64,
}

/// The line the run is logged as: fixed keys and numbers only, `--` for a time no report held.
impl fmt::Display for SequenceResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // S6 is scene 6 of the scene set.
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

/// The value at the nearest rank of `percent` (1 to 100) in `sorted`, or `None` for no value.
/// The median of an even count is the lower of the two middle values.
fn nearest_rank(sorted: &[u64], percent: usize) -> Option<u64> {
    let rank = (percent * sorted.len()).div_ceil(100);
    sorted.get(rank.max(1) - 1).copied()
}

/// The steps counted so far and the reports taken at them.
struct Samples {
    steps: u32,
    /// The report seen at the step [`REPORT_LAG_FRAMES`], and then the last one taken.
    seen: Option<FrameReport>,
    gpu_ns: Vec<u64>,
    damage_pixels: u64,
}

impl Samples {
    /// Room for a report at every step, so taking one never grows the list.
    fn new() -> Samples {
        Samples {
            steps: 0,
            seen: None,
            gpu_ns: Vec::with_capacity(SEQUENCE_STEPS as usize),
            damage_pixels: 0,
        }
    }

    /// Counts a step, and takes `report` when it is a new one. A report seen at one of the
    /// first [`REPORT_LAG_FRAMES`] steps holds frames of the page before the run (its GPU time
    /// is of a frame two draws back), so the one seen at the last of them is only the
    /// baseline.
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

/// A stopped ticker that counts [`SEQUENCE_STEPS`] spinner steps once started, then calls
/// `on_done` with what the reports of the run gave and stops. Its first call finds the grid
/// and counts nothing; every later call is at a grid line, the frame the spinner steps in, so
/// the ticker draws no frame of its own. `report` is read once per step.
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

/// Hands the numbers to the host's log, which an app reaches only through warnings: one fixed
/// kind for each number, its value as the count. A time no report held is left out.
pub(super) fn log_result(result: SequenceResult) {
    warn("SequenceFrames", u64::from(result.frames));
    if let (Some(median), Some(p90)) = (result.gpu_median_ns, result.p90_ns) {
        warn("SequenceGpuMedianNs", median);
        warn("SequenceGpuP90Ns", p90);
    }
    warn("SequenceDamagePixels", result.damage_pixels);
}
