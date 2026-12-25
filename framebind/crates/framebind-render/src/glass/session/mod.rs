//! Whether a backend draws glass for the rest of the session: the floor a GPU must reach, and the
//! budget of GPU time the glass pass must keep. Pure, with no clock of its own, and the same for every
//! backend: one says at its creation whether its GPU reaches the floor ([`GlassSession::start`]), then
//! hands over the time of its glass work for each frame it drew, or none ([`GlassSession::note_frame`]).
//! When either says no, the backend lets its glass targets go, zeroed, and draws every surface as its
//! fallback.
//!
//! **Only continuous drawing counts against the budget.** A GPU with little to do runs at a low clock.
//! Drawn 250 ms apart, 49 or 50 of 50 frames of one full-screen sheet were over the budget on an M4, in
//! each of four runs; drawn 8 ms apart, 1 to 39 of them (a rented virtual Mac, 2026-12-25). Thirty blinks
//! of a caret under glass are no measure of the GPU.
//!
//! **There is no way back.** The answer is kept for the process and not for the backend: a host drops its
//! backend when it loses its surface (an app in the background) and makes another, which must not bring
//! the glass back in the middle of a session. A second backend alive at the same time, of another window,
//! asks [`has_ended`] before each frame it plans.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(crate) use super::GlassTime;
use crate::warnings::WarningLog;

/// The most GPU time the glass work of one frame (its backdrops and their blurs, not the surfaces in
/// the main pass) may take: 24 % of a frame at 120 Hz and 12 % of one at 60 Hz.
pub(crate) const GLASS_BUDGET_NS: i64 = 2_000_000;

/// How many frames in a row must pass [`GLASS_BUDGET_NS`] before the glass goes, and
/// [`GLASS_BUDGET_SPAN`] from the first of them to the last. One slow frame, or a few after a GPU woke
/// from a low clock, change nothing.
pub(crate) const GLASS_BUDGET_FRAMES: u32 = 30;

/// How long the run of [`GLASS_BUDGET_FRAMES`] must last: 30 frames alone are a quarter of a second at
/// 120 Hz, which is short for a decision that holds until the app ends.
pub(crate) const GLASS_BUDGET_SPAN: Duration = Duration::from_millis(500);

/// The most time between the draws of two timed frames of one run, besides what the glass of the first
/// took the GPU: past it the drawing was not continuous, and the run starts again.
pub(crate) const GLASS_RUN_GAP: Duration = Duration::from_millis(100);

/// A GPU time below this is no measure, and the frame counts as one with no time. A virtual Mac's GPU
/// reports such times for work that takes a thousand times as long.
const MIN_GPU_NS: u64 = 1_000;

/// Noted once a session when the GPU is below the floor glass needs.
pub(crate) const WARN_GLASS_GPU: &str = "GlassGpuTooWeak";

/// Noted once a session when a run of frames passed the budget ([`GLASS_BUDGET_FRAMES`]).
pub(crate) const WARN_GLASS_BUDGET: &str = "GlassOverBudget";

/// The lowest Apple GPU family that draws glass: the A13's, the oldest iPhone chip on which Apple's own
/// system draws Liquid Glass. iPadOS 26 also runs on iPads with an A12 (iPad 8, iPad mini 5, iPad Air 3),
/// which Apple's table puts in `Apple5`: those draw solid surfaces here.
const MIN_APPLE_FAMILY: u32 = 6;

/// What a Metal device answered about its GPU families.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MetalFamilies {
    /// The highest `n` of the families `Apple<n>` it supports, 0 for none.
    pub(crate) apple: u32,
    /// Whether it supports the family `Mac2`: every Apple silicon Mac, the Intel Macs that draw with
    /// Metal 3, and the GPU of a virtual Mac, whose Apple family is low.
    pub(crate) mac2: bool,
}

impl MetalFamilies {
    /// Whether glass is drawn on such a GPU.
    pub(crate) fn draw_glass(self) -> bool {
        self.apple >= MIN_APPLE_FAMILY || self.mac2
    }
}

/// Frames over the budget, drawn one after the other, with no timed frame within it between them.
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

    /// The run with `time` in it, or a new one of `time` alone when it was drawn too long after the last.
    /// A frame that took the GPU long explains that much of the gap itself: on a GPU so slow that it draws
    /// five frames a second, the drawing is continuous all the same.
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

    /// Whether the run ends the session's glass.
    fn spends_the_budget(&self) -> bool {
        self.frames >= GLASS_BUDGET_FRAMES
            && self.last.drawn.saturating_duration_since(self.first) >= GLASS_BUDGET_SPAN
    }
}

/// The glass of one backend, while the session has any.
pub(crate) struct GlassSession {
    /// The run that the last timed frame belongs to; `None` when that frame kept the budget.
    run: Option<Run>,
}

impl GlassSession {
    /// The session's glass for a new backend whose GPU reaches the floor or not (`strong`). `None`: this
    /// session draws no glass, and the backend draws the fallbacks from its first frame on. A weak GPU
    /// is noted in `warnings` the first time.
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

    /// Counts one drawn frame by its glass work; the frames come in the order they were drawn in. `None`
    /// counts neither way: a frame that kept every backdrop did no such work, one whose work held something
    /// else (an atlas upload) has no time of its own, and some GPUs report none now and then, or one under
    /// [`MIN_GPU_NS`]. False from the frame on that ends the session's glass, which is noted in `warnings`
    /// once.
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

/// Set once the process's glass has ended. Relaxed: it guards no other data, and a second backend that
/// draws on another thread may see it a frame late.
#[cfg(not(test))]
static ENDED: AtomicBool = AtomicBool::new(false);

// Tests run side by side in one process: each has the flag of its own thread.
#[cfg(test)]
thread_local! {
    static ENDED: AtomicBool = const { AtomicBool::new(false) };
}

/// Whether the process's glass has ended, by any backend.
pub(crate) fn has_ended() -> bool {
    #[cfg(not(test))]
    let ended = ENDED.load(Ordering::Relaxed);
    #[cfg(test)]
    let ended = ENDED.with(|ended| ended.load(Ordering::Relaxed));
    ended
}

/// Ends the session's glass for `why`.
fn end(why: &'static str, warnings: &mut WarningLog) {
    #[cfg(not(test))]
    ENDED.store(true, Ordering::Relaxed);
    #[cfg(test)]
    ENDED.with(|ended| ended.store(true, Ordering::Relaxed));
    warnings.note(why);
}

/// Tests of a backend: the times of its frames, in place of the GPU's and the clock's.
#[cfg(test)]
pub(crate) struct ToldTimes {
    gpu_ns: u64,
    gap: Duration,
    drawn: std::cell::Cell<Instant>,
}

#[cfg(test)]
impl ToldTimes {
    /// Frames of `gpu_ns` each, drawn `gap` apart.
    pub(crate) fn every(gap: Duration, gpu_ns: u64) -> ToldTimes {
        ToldTimes {
            gpu_ns,
            gap,
            drawn: std::cell::Cell::new(Instant::now()),
        }
    }

    /// As [`ToldTimes::every`], at a gap of drawing without a pause at which the thirtieth frame of a run
    /// is past [`GLASS_BUDGET_SPAN`] too.
    pub(crate) fn steady(gpu_ns: u64) -> ToldTimes {
        ToldTimes::every(Duration::from_millis(20), gpu_ns)
    }

    /// The next frame's.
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
