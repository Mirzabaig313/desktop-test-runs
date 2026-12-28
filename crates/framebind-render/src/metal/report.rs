//! What the renderer keeps for the frame report: the CPU time of the last draw, and the GPU times
//! of the last frame and the last glass pass that were read. The glass times are read without a
//! report too, for the pass's budget (`glass/session/mod.rs`).

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLCommandBufferStatus};

use crate::glass::GlassTime;
#[cfg(test)]
use crate::glass::session::ToldTimes;

type CommandBuffer = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

/// Metal gives times in seconds.
const NS_PER_SECOND: f64 = 1_000_000_000.0;

/// The GPU time of the last command buffer of one kind that was read. In cells because
/// `frame_report` takes `&self`.
#[derive(Default)]
struct LastSpan {
    ns: Cell<Option<u64>>,
    /// A buffer that was taken before its status was `Completed`, until when its `GPUEndTime` is 0.
    unread: RefCell<Option<CommandBuffer>>,
}

impl LastSpan {
    /// Takes a buffer that has signalled and reads it, or keeps it when it has not completed.
    /// Returns the time of the buffer kept before, then that of `buffer`.
    fn take(&self, buffer: CommandBuffer) -> [Option<u64>; 2] {
        let earlier = self.read_kept();
        if is_completed(&buffer) {
            return [earlier, self.note(&buffer)];
        }
        *self.unread.borrow_mut() = Some(buffer);
        [earlier, None]
    }

    /// The last time read, in nanoseconds. It belongs to a draw two or three before the latest.
    fn ns(&self) -> Option<u64> {
        self.read_kept();
        self.ns.get()
    }

    /// Reads the kept buffer if it has completed.
    fn read_kept(&self) -> Option<u64> {
        let mut kept = self.unread.borrow_mut();
        if !kept.as_deref().is_some_and(is_completed) {
            return None;
        }
        kept.take().and_then(|buffer| self.note(&buffer))
    }

    fn note(&self, buffer: &ProtocolObject<dyn MTLCommandBuffer>) -> Option<u64> {
        let span = gpu_span_ns(buffer.GPUStartTime(), buffer.GPUEndTime());
        self.ns.set(keep_earlier(self.ns.get(), span));
        span
    }

    /// Waits for the kept buffer and reads it.
    #[cfg(test)]
    fn finish_kept(&self) {
        if let Some(buffer) = self.unread.borrow().as_deref() {
            buffer.waitUntilCompleted();
        }
        self.read_kept();
    }
}

/// The numbers of the report. While it is off, no frame's GPU time is read.
#[derive(Default)]
pub(super) struct Timing {
    on: bool,
    render_ns: u64,
    frame: LastSpan,
    glass: LastSpan,
    /// When the frame of the last glass buffer was drawn.
    glass_drawn: Cell<Option<Instant>>,
    /// A glass time that a report read before the budget counted it.
    uncounted: Cell<Option<GlassTime>>,
    /// Read in place of the GPU's glass times.
    #[cfg(test)]
    pub(super) told_glass: Option<ToldTimes>,
}

impl Timing {
    pub(super) fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    pub(super) fn is_on(&self) -> bool {
        self.on
    }

    /// Also called while the report is off. A skipped or failed draw leaves the number as it was.
    pub(super) fn note_render(&mut self, elapsed: Duration) {
        self.render_ns = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
    }

    pub(super) fn render_ns(&self) -> u64 {
        self.render_ns
    }

    /// Takes a frame's command buffer, which has signalled.
    pub(super) fn take_buffer(&self, buffer: CommandBuffer) {
        if self.on {
            self.frame.take(buffer);
        }
    }

    /// Takes a glass pass's command buffer, whose frame was drawn at `drawn`, when the report is on
    /// or the pass is `timed`. Returns the times no earlier call returned, in the order of their
    /// frames. A buffer that is replaced before it completes never gives one.
    pub(super) fn take_glass_buffer(
        &self,
        buffer: CommandBuffer,
        drawn: Instant,
        timed: bool,
    ) -> [Option<GlassTime>; 2] {
        if !self.on && !timed {
            return [None; 2];
        }
        #[cfg(test)]
        if let Some(told) = &self.told_glass {
            return [Some(told.next()), None];
        }
        let kept_drawn = self.glass_drawn.replace(Some(drawn));
        let [earlier, this] = self.glass.take(buffer);
        // At most one of the two is there: when a report read the kept buffer, `take` finds none.
        let earlier = glass_time(kept_drawn, earlier).or(self.uncounted.take());
        [earlier, glass_time(Some(drawn), this)]
    }

    pub(super) fn gpu_ns(&self) -> Option<u64> {
        self.frame.ns()
    }

    pub(super) fn glass_gpu_ns(&self) -> Option<u64> {
        if let Some(time) = glass_time(self.glass_drawn.get(), self.glass.read_kept()) {
            self.uncounted.set(Some(time));
        }
        self.glass.ns()
    }

    #[cfg(test)]
    pub(super) fn finish_kept_buffer(&self) {
        self.frame.finish_kept();
        self.glass.finish_kept();
    }
}

fn glass_time(drawn: Option<Instant>, gpu_ns: Option<u64>) -> Option<GlassTime> {
    Some(GlassTime {
        drawn: drawn?,
        gpu_ns: gpu_ns?,
    })
}

fn is_completed(buffer: &ProtocolObject<dyn MTLCommandBuffer>) -> bool {
    buffer.status() == MTLCommandBufferStatus::Completed
}

/// A read with no usable time keeps the number before it.
pub(super) fn keep_earlier(earlier: Option<u64>, read: Option<u64>) -> Option<u64> {
    read.or(earlier)
}

/// The time between `start` and `end`, in nanoseconds. `None` when it is no measure: Metal reads 0
/// before the buffer started and before its completion arrived.
pub(super) fn gpu_span_ns(start: f64, end: f64) -> Option<u64> {
    let usable = |seconds: f64| seconds.is_finite() && seconds > 0.0;
    if !usable(start) || !usable(end) || end <= start {
        return None;
    }
    Some(((end - start) * NS_PER_SECOND).round() as u64).filter(|&ns| ns > 0)
}
