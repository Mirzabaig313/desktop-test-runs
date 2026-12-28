//! The last picture of a new surface's first frames, drawn again once they have ended.
//!
//! Apple's compositor can lose the last of several frames presented quickly on a `CAMetalLayer` it has
//! just been given: an earlier picture stays on the screen until the next frame, for good on a page at
//! rest. The lost one may be the frame that hides something, and nothing tells the app: the frame is
//! committed and completed like any other. One more frame a little later ends it.

use super::HostCore;
use super::return_check::RETURN_CHECK_MAX_NS;

/// How long after the newest frame the first extra one comes, in ns of frame time: an old picture goes soon.
const DRAW_AGAIN_FIRST_NS: i64 = 100_000_000;

/// How long after that the second comes: 300 ms after the last frame of a page at rest, which is what
/// iPhones proved. It also stands in for a first that came too soon after a late commit.
const DRAW_AGAIN_SECOND_NS: i64 = 200_000_000;

/// The waits before the extra frames, in order.
const WAITS_NS: [i64; 2] = [DRAW_AGAIN_FIRST_NS, DRAW_AGAIN_SECOND_NS];

/// A new surface that has not had both extra frames.
#[derive(Debug, Default)]
pub(super) struct NewSurface {
    /// The time of its newest frame.
    newest_ns: i64,
    /// What [`WAITS_NS`] counts from: the newest frame, or when that was last seen not committed; `None`
    /// before the first.
    quiet_since: Option<i64>,
    /// How many extra frames came.
    again: usize,
}

impl NewSurface {
    /// When the next extra frame is due.
    fn due_ns(&self) -> Option<i64> {
        let wait = WAITS_NS.get(self.again)?;
        Some(self.quiet_since?.saturating_add(*wait))
    }
}

impl HostCore {
    /// For a platform whose compositor can lose the last of the first frames on a new surface (Apple's):
    /// from now on each surface given to [`HostCore::attach`] gets its newest picture drawn again about
    /// 100 ms and 300 ms after its first frames ended, and then rests. A page that goes on changing gets
    /// none until it rests, and one drawn for another reason when an extra one is due counts as that one.
    /// [`HostCore::next_deadline_ns`] tells the shell when to call.
    pub fn draw_again_on_new_surfaces(&mut self) {
        self.draws_again = true;
    }

    /// When the next extra frame is due.
    pub(super) fn draw_again_ns(&self) -> Option<i64> {
        self.new_surface.as_ref()?.due_ns()
    }

    /// Before a frame at `now_ns`: has the app painted in full when an extra frame is due. While the
    /// newest frame waits for its commit the time starts again, so an extra one never follows it closely;
    /// after [`RETURN_CHECK_MAX_NS`] without a commit there is nothing to draw again, and the page rests.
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

    /// After a frame at `now_ns`, before which the last number handed over was `handed_over`: when it
    /// was handed over, the time to the next extra one starts again.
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
