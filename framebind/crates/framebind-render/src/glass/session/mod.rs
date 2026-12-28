//! Whether glass is drawn for the rest of the process. It ends when the GPU is too weak, or when
//! the glass work of many frames in a row takes too long. Every surface then draws its fallback.
//!
//! Only continuous drawing counts. A GPU with little to do runs at a low clock and is slow, so the
//! occasional frame of a blinking caret says nothing.
//!
//! The end is final and applies to the whole process. A backend is dropped and made again when an
//! app comes back from the background, and the look must not change then.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(crate) use super::GlassTime;
use crate::warnings::WarningLog;

/// The most GPU time a frame's backdrops and blurs may take, in nanoseconds: 24 % of a frame at 120
/// Hz.
pub(crate) const GLASS_BUDGET_NS: i64 = 2_000_000;

/// How many frames in a row must be over [`GLASS_BUDGET_NS`] before glass ends.
pub(crate) const GLASS_BUDGET_FRAMES: u32 = 30;

/// How long those frames must span. 30 frames at 120 Hz are only a quarter of a second.
pub(crate) const GLASS_BUDGET_SPAN: Duration = Duration::from_millis(500);

/// A longer pause between two frames starts the count again.
pub(crate) const GLASS_RUN_GAP: Duration = Duration::from_millis(100);

/// A shorter GPU time is ignored. A virtual Mac's GPU reports such times for long work.
const MIN_GPU_NS: u64 = 1_000;

/// The GPU is too weak for glass.
pub(crate) const WARN_GLASS_GPU: &str = "GlassGpuTooWeak";

/// Too many frames in a row were over the budget.
pub(crate) const WARN_GLASS_BUDGET: &str = "GlassOverBudget";

/// The A13's family, the oldest iPhone chip that runs iOS 26.
const MIN_APPLE_FAMILY: u32 = 6;

/// The GPU families a Metal device supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MetalFamilies {
    /// The highest `n` of `Apple<n>`, or 0.
    pub(crate) apple: u32,
    /// The family `Mac2`: Apple silicon Macs, Intel Macs with Metal 3, and virtual Macs, whose
    /// Apple family is low.
    pub(crate) mac2: bool,
}

impl MetalFamilies {
    /// Whether such a GPU is fast enough for glass.
    pub(crate) fn draw_glass(self) -> bool {
        self.apple >= MIN_APPLE_FAMILY || self.mac2
    }
}

/// Consecutive frames over the budget.
#[derive(Clone, Copy)]
struct Run {
    first: Instant,
    last: GlassTime,
    frames: u32,
}

impl Run {
    fn new(time: GlassTime) -> Run {
        Run {
            first: time.drawn,
            last: time,
            frames: 1,
        }
    }

    /// Adds a frame, or starts a new run after a pause. The GPU time of the last frame is not a
    /// pause: a very slow GPU also draws continuously.
    fn with(self, time: GlassTime) -> Run {
        let gap = time.drawn.saturating_duration_since(self.last.drawn);
        if gap > GLASS_RUN_GAP + Duration::from_nanos(self.last.gpu_ns) {
            return Run::new(time);
        }
        Run {
            last: time,
            frames: self.frames.saturating_add(1),
            ..self
        }
    }

    /// Whether the run is long enough to end glass.
    fn spends_the_budget(&self) -> bool {
        self.frames >= GLASS_BUDGET_FRAMES
            && self.last.drawn.saturating_duration_since(self.first) >= GLASS_BUDGET_SPAN
    }
}

/// Tracks the glass budget for one backend.
pub(crate) struct GlassSession {
    /// `None` when the last timed frame was within the budget.
    run: Option<Run>,
}

impl GlassSession {
    /// `strong` says whether the GPU is fast enough. `None` when it is not, or when glass has
    /// already ended.
    pub(crate) fn start(strong: bool, warnings: &mut WarningLog) -> Option<GlassSession> {
        if has_ended() {
            return None;
        }
        if !strong {
            end(WARN_GLASS_GPU, warnings);
            return None;
        }
        Some(GlassSession { run: None })
    }

    /// Counts a drawn frame. Returns false once glass has ended.
    ///
    /// `time` is `None` when the frame did no glass work, or when its GPU time is unknown or
    /// includes other work. Such a frame is ignored.
    #[must_use]
    pub(crate) fn note_frame(
        &mut self,
        time: Option<GlassTime>,
        warnings: &mut WarningLog,
    ) -> bool {
        if has_ended() {
            return false;
        }
        let Some(time) = time.filter(|time| time.gpu_ns >= MIN_GPU_NS) else {
            return true;
        };
        if time.gpu_ns <= GLASS_BUDGET_NS as u64 {
            self.run = None;
            return true;
        }
        let run = self.run.map_or(Run::new(time), |run| run.with(time));
        self.run = Some(run);
        if !run.spends_the_budget() {
            return true;
        }
        end(WARN_GLASS_BUDGET, warnings);
        false
    }
}

/// `Relaxed`, since it guards no other data. Another thread may see it a frame late.
#[cfg(not(test))]
static ENDED: AtomicBool = AtomicBool::new(false);

// Per thread, since tests share a process.
#[cfg(test)]
thread_local! {
    static ENDED: AtomicBool = const { AtomicBool::new(false) };
}

/// Whether glass has ended in this process.
pub(crate) fn has_ended() -> bool {
    #[cfg(not(test))]
    let ended = ENDED.load(Ordering::Relaxed);
    #[cfg(test)]
    let ended = ENDED.with(|ended| ended.load(Ordering::Relaxed));
    ended
}

fn end(why: &'static str, warnings: &mut WarningLog) {
    #[cfg(not(test))]
    ENDED.store(true, Ordering::Relaxed);
    #[cfg(test)]
    ENDED.with(|ended| ended.store(true, Ordering::Relaxed));
    warnings.note(why);
}

/// Made-up frame times for tests of a backend.
#[cfg(test)]
pub(crate) struct ToldTimes {
    gpu_ns: u64,
    gap: Duration,
    drawn: std::cell::Cell<Instant>,
}

#[cfg(test)]
impl ToldTimes {
    /// Frames of `gpu_ns`, drawn `gap` apart.
    pub(crate) fn every(gap: Duration, gpu_ns: u64) -> ToldTimes {
        ToldTimes {
            gpu_ns,
            gap,
            drawn: std::cell::Cell::new(Instant::now()),
        }
    }

    /// Drawn without a pause, so that 30 frames span more than [`GLASS_BUDGET_SPAN`].
    pub(crate) fn steady(gpu_ns: u64) -> ToldTimes {
        ToldTimes::every(Duration::from_millis(20), gpu_ns)
    }

    /// The time of the next frame.
    pub(crate) fn next(&self) -> GlassTime {
        self.drawn.set(self.drawn.get() + self.gap);
        GlassTime {
            drawn: self.drawn.get(),
            gpu_ns: self.gpu_ns,
        }
    }
}

#[cfg(test)]
mod tests;
