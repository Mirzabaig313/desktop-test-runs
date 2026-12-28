//! Extra frames after a return to the screen. The system can refuse the first frame's GPU work, and
//! a renderer notices that only some frames later. A page at rest would stay empty.

use framebind_render::backend::FAILED_FRAME_FOUND_BY;

use super::HostCore;
use crate::render_thread::RenderThread;

/// How long the check goes on, in ns of frame time, if the renderer commits too few frames to
/// finish it.
pub(crate) const RETURN_CHECK_MAX_NS: i64 = 5_000_000_000;

const RETURN_CHECK_LATE_LINE: &str = "return_check=late";

#[derive(Debug, Default)]
pub(super) struct ReturnCheck {
    /// Full repaints that the renderer has committed.
    committed: u32,
    /// The repaint that was handed over but not committed yet.
    waits_for: Option<u64>,
    /// The time of the first frame.
    since_ns: Option<i64>,
}

impl HostCore {
    /// Draws the next frames in full until the renderer has committed [`FAILED_FRAME_FOUND_BY`] of
    /// them, has stopped, or [`RETURN_CHECK_MAX_NS`] has passed.
    pub(crate) fn check_next_frames(&mut self) {
        self.return_check = Some(ReturnCheck::default());
    }

    /// Called before a frame. Ends a finished check, or requests a full repaint once the previous
    /// one was committed.
    pub(super) fn continue_return_check(&mut self, now_ns: i64) {
        let Some(check) = &mut self.return_check else {
            return;
        };
        let committed = |number: &mut u64| self.progress.presented() >= *number;
        if check.waits_for.take_if(committed).is_some() {
            check.committed += 1;
        }
        let late =
            now_ns.saturating_sub(*check.since_ns.get_or_insert(now_ns)) >= RETURN_CHECK_MAX_NS;
        let stopped = !self.render.as_ref().is_some_and(RenderThread::is_drawing);
        let through = check.committed >= FAILED_FRAME_FOUND_BY;
        if late && !through && !stopped {
            (self.log)(RETURN_CHECK_LATE_LINE);
        }
        if through || stopped || late {
            self.return_check = None;
        } else if check.waits_for.is_none() {
            self.app.repaint_all();
        }
    }

    /// Called after a frame, with the last frame number before it. True while the check goes on.
    pub(super) fn note_return_check(&mut self, handed_over: u64) -> bool {
        let submitted = self.progress.submitted();
        let Some(check) = &mut self.return_check else {
            return false;
        };
        if check.waits_for.is_none() && submitted > handed_over {
            check.waits_for = Some(submitted);
        }
        true
    }
}
