//! The steps of [`App::frame`] after its paint. They run app code, and a panic there loses the
//! scene the frame painted.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::App;

impl App {
    /// Runs the steps after a frame's paint. `wiped` tells whether a wipe ran since the paint
    /// before it.
    ///
    /// When a step panics, the page has to be painted again, and a scene the renderer gives back
    /// still dates from before the wipe.
    pub(super) fn after_paint(&mut self, wiped: bool) {
        let ran = catch_unwind(AssertUnwindSafe(|| {
            // Before `wants_next` is read: a hover handler may write a signal.
            self.recheck_hover();
            self.publish_edit_geometry();
            self.publish_image_states();
            self.finish_pending_step();
            self.reveal_focus(true);
        }));
        if let Err(panic) = ran {
            self.tree.borrow_mut().paint_dirty = true;
            self.wiped_since_paint |= wiped;
            resume_unwind(panic);
        }
    }
}
