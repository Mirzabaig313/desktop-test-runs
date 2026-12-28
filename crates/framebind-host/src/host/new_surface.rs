//! Draws a new surface's last picture again.
//!
//! Apple's compositor can lose the last of several frames presented quickly on a new
//! `CAMetalLayer`, although it completes like any other. An older picture then stays on the screen,
//! which matters if the lost frame hid something. Another frame a little later fixes it.

use super::HostCore;
use super::return_check::RETURN_CHECK_MAX_NS;

/// From the newest frame to the first extra one, in ns of frame time.
const DRAW_AGAIN_FIRST_NS: i64 = 100_000_000;

/// From there to the second. It also covers a first one that came too soon after a late commit.
const DRAW_AGAIN_SECOND_NS: i64 = 200_000_000;

/// The waits before the extra frames.
const WAITS_NS: [i64; 2] = [DRAW_AGAIN_FIRST_NS, DRAW_AGAIN_SECOND_NS];

/// A new surface that still waits for extra frames.
#[derive(Debug, Default)]
pub(super) struct NewSurface {
    /// The time of its newest frame.
    newest_ns: i64,
    /// The time from which [`WAITS_NS`] counts. `None` before the first frame.
    quiet_since: Option<i64>,
    again: usize,
}

impl NewSurface {
    fn due_ns(&self) -> Option<i64> {
        let wait = WAITS_NS.get(self.again)?;
        Some(self.quiet_since?.saturating_add(*wait))
    }
}

impl HostCore {
    /// From now on each new surface gets its newest picture drawn again about 100 ms and 300 ms
    /// after its first frames. For platforms whose compositor can lose a frame there (Apple's). A
    /// page that keeps changing gets none until it rests. [`HostCore::next_deadline_ns`] reports
    /// when they are due.
    pub fn draw_again_on_new_surfaces(&mut self) {
        self.draws_again = true;
    }

    pub(super) fn draw_again_ns(&self) -> Option<i64> {
        self.new_surface.as_ref()?.due_ns()
    }

    /// Called before a frame. Requests a full repaint if an extra frame is due. The wait starts
    /// again while the newest frame is not committed, and ends after [`RETURN_CHECK_MAX_NS`].
    pub(super) fn draw_again_when_due(&mut self, now_ns: i64) {
        let committed = self.progress.presented() >= self.progress.submitted();
        let Some(surface) = &mut self.new_surface else {
            return;
        };
        if surface.due_ns().is_none_or(|due| now_ns < due) {
            return;
        }
        if committed {
            surface.again += 1;
            self.app.repaint_all();
        } else {
            surface.quiet_since = Some(now_ns);
        }
        let gives_up =
            !committed && now_ns.saturating_sub(surface.newest_ns) >= RETURN_CHECK_MAX_NS;
        if gives_up || surface.again == WAITS_NS.len() {
            self.new_surface = None;
        }
    }

    /// Called after a frame, with the last frame number before it. A new frame restarts the wait.
    pub(super) fn note_new_surface(&mut self, now_ns: i64, handed_over: u64) {
        let submitted = self.progress.submitted();
        if let Some(surface) = &mut self.new_surface
            && submitted > handed_over
        {
            surface.newest_ns = now_ns;
            surface.quiet_since = Some(now_ns);
        }
    }
}
