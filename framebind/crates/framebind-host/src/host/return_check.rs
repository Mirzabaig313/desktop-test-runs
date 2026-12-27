//! The frames after a return to the screen that find out whether the system refused the first one's GPU
//! work. An app at rest draws one frame, and a renderer looks at a frame's result only some frames
//! later, so without these a page whose first frame was refused would stay empty.

use framebind_render::backend::FAILED_FRAME_FOUND_BY;

use super::HostCore;
use crate::render_thread::RenderThread;

/// How long the check goes on, in ns of frame time, when the renderer commits too few frames to end it
/// (no drawable comes): then the page rests, and what draws it next finds out.
pub(crate) const RETURN_CHECK_MAX_NS: i64 = 5_000_000_000;

/// The log line of a check that ran out of time.
const RETURN_CHECK_LATE_LINE: &str = "return_check=late";

/// How far the check is.
#[derive(Debug, Default)]
pub(super) struct ReturnCheck {
    /// How many full repaints the renderer has committed.
    committed: u32,
    /// The number of the repaint handed over and not seen committed.
    waits_for: Option<u64>,
    /// The time of its first frame.
    since_ns: Option<i64>,
}

impl HostCore {
    /// The next frames are drawn in full, one after the other, until the renderer has committed
    /// [`FAILED_FRAME_FOUND_BY`] of them, or stopped, or [`RETURN_CHECK_MAX_NS`] went by. Until then
    /// [`HostCore::frame`] wants a next one. A new surface or none ends the check.
    pub(crate) fn check_next_frames(&mut self) {
        self.return_check = Some(ReturnCheck::default());
    }

    /// Before a frame at `now_ns`: ends a check that is through, or has the app painted in full when the
    /// repaint before was committed.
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

    /// After a frame, before which the last number handed over was `handed_over`: takes the number of
    /// the repaint. True while the check goes on.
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
