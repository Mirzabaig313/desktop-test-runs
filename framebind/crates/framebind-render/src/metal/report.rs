//! What the Metal renderer keeps for the frame report (`MetalBackend::frame_report`): whether
//! the app asked for one, the render thread's time to record and commit the last draw, and the
//! GPU time of the last command buffer whose status was `Completed`, of a frame and of its glass
//! pass. The glass pass's times are read without a report too, for its budget
//! (`glass/session/mod.rs`).

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLCommandBufferStatus};

use crate::glass::GlassTime;
#[cfg(test)]
use crate::glass::session::ToldTimes;

type CommandBuffer = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

/// Nanoseconds in a second: Metal gives times as `CFTimeInterval`, seconds in a double.
const NS_PER_SECOND: f64 = 1_000_000_000.0;

/// The GPU time of the last command buffer of one kind that was read. It sits behind cells because
/// `frame_report` takes `&self` and reads a kept buffer as it completes.
#[derive(Default)]
struct LastSpan {
    ns: Cell<Option<u64>>,
    /// The last buffer a slot wait took before its status was `Completed`, which Metal reports
    /// when the CPU has the completion notification; until then its `GPUEndTime` reads 0.
    /// Moving the `Retained` allocates nothing.
    unread: RefCell<Option<CommandBuffer>>,
}

impl LastSpan {
    /// Takes `buffer`, which a slot wait saw signalled. The kept buffer of an earlier wait is read
    /// first if it has completed, then `buffer` is read if it has completed, else kept (replacing the
    /// earlier one) for a later call or for [`LastSpan::ns`]. The times it read, the earlier buffer's
    /// first.
    fn take(&self, buffer: CommandBuffer) -> [Option<u64>; 2] {
        let earlier = self.read_kept();
        if is_completed(&buffer) {
            return [earlier, self.note(&buffer)];
        }
        *self.unread.borrow_mut() = Some(buffer);
        [earlier, None]
    }

    /// The time of the last buffer that was read, in nanoseconds, or `None` before one was. A buffer
    /// is read only once its status is `Completed`, which comes after the event its slot waits for,
    /// so the value belongs to a draw two or three before the latest. A time that reads nothing
    /// leaves the number from the buffer before. Reads the kept buffer first if it has completed
    /// since.
    fn ns(&self) -> Option<u64> {
        self.read_kept();
        self.ns.get()
    }

    /// Reads the kept buffer if it has completed, and returns its time; a buffer still running stays
    /// kept.
    fn read_kept(&self) -> Option<u64> {
        let mut kept = self.unread.borrow_mut();
        if !kept.as_deref().is_some_and(is_completed) {
            return None;
        }
        kept.take().and_then(|buffer| self.note(&buffer))
    }

    /// Reads the time of `buffer`, a buffer whose status is `Completed`.
    fn note(&self, buffer: &ProtocolObject<dyn MTLCommandBuffer>) -> Option<u64> {
        let span = gpu_span_ns(buffer.GPUStartTime(), buffer.GPUEndTime());
        self.ns.set(keep_earlier(self.ns.get(), span));
        span
    }

    /// Waits for the kept buffer to complete and reads it: a test's way to get a time without a
    /// race. Production never waits.
    #[cfg(test)]
    fn finish_kept(&self) {
        if let Some(buffer) = self.unread.borrow().as_deref() {
            buffer.waitUntilCompleted();
        }
        self.read_kept();
    }
}

/// The report's numbers. The switch is the config's `wants_frame_report`: with it off no time is
/// read from a frame's command buffer, a glass pass's only for the budget, and the backend makes no
/// report.
#[derive(Default)]
pub(super) struct Timing {
    on: bool,
    render_ns: u64,
    frame: LastSpan,
    glass: LastSpan,
    /// When the frame of the glass buffer last taken was drawn: the one `glass` keeps, if it keeps one.
    glass_drawn: Cell<Option<Instant>>,
    /// A glass time that a report read before the budget counted it.
    uncounted: Cell<Option<GlassTime>>,
    /// Tests: every glass time read from here on, in place of the GPU's.
    #[cfg(test)]
    pub(super) told_glass: Option<ToldTimes>,
}

impl Timing {
    /// Turns the report on or off.
    pub(super) fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    /// Whether the app asked for a report.
    pub(super) fn is_on(&self) -> bool {
        self.on
    }

    /// Records the CPU time the last committed draw took to record and commit. It runs whether or
    /// not the report is on (the draw is timed for its `FrameStats` anyway); a draw that was
    /// skipped or failed does not call it, so its number stays as it was.
    pub(super) fn note_render(&mut self, elapsed: Duration) {
        self.render_ns = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
    }

    /// The render time last noted, in nanoseconds.
    pub(super) fn render_ns(&self) -> u64 {
        self.render_ns
    }

    /// Takes a frame's command buffer, which a slot wait saw signalled, when the report is on; with
    /// it off the buffer is dropped.
    pub(super) fn take_buffer(&self, buffer: CommandBuffer) {
        if self.on {
            self.frame.take(buffer);
        }
    }

    /// [`Timing::take_buffer`] for the command buffer of a frame's glass pass, when the report is on or
    /// the pass is `timed`; its frame was drawn at `drawn`. The times no earlier call returned, in the
    /// order of their frames: each buffer's is returned once, or never when the GPU reported none or the
    /// buffer was replaced before it completed.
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
        // A report that read the kept buffer left none for `take`: one of the two is `None`.
        let earlier = glass_time(kept_drawn, earlier).or(self.uncounted.take());
        [earlier, glass_time(Some(drawn), this)]
    }

    /// The GPU time of the last frame's command buffer that was read ([`LastSpan::ns`]).
    pub(super) fn gpu_ns(&self) -> Option<u64> {
        self.frame.ns()
    }

    /// The GPU time of the last glass pass's command buffer that was read.
    pub(super) fn glass_gpu_ns(&self) -> Option<u64> {
        if let Some(time) = glass_time(self.glass_drawn.get(), self.glass.read_kept()) {
            self.uncounted.set(Some(time));
        }
        self.glass.ns()
    }

    /// Waits for the kept buffers to complete and reads them, for a test.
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

/// The number after a read: `read` when it holds a time, else the `earlier` number. A time that
/// means nothing never erases the one before.
pub(super) fn keep_earlier(earlier: Option<u64>, read: Option<u64>) -> Option<u64> {
    read.or(earlier)
}

/// The time between `start` and `end`, host-clock seconds as a command buffer reports them, in
/// nanoseconds. `None` for a time that is no measure: a 0 (Metal reads 0 before the buffer
/// started and before its completion arrived), one that is not finite or is negative, an end that
/// is not after the start.
pub(super) fn gpu_span_ns(start: f64, end: f64) -> Option<u64> {
    let usable = |seconds: f64| seconds.is_finite() && seconds > 0.0;
    if !usable(start) || !usable(end) || end <= start {
        return None;
    }
    Some(((end - start) * NS_PER_SECOND).round() as u64).filter(|&ns| ns > 0)
}
