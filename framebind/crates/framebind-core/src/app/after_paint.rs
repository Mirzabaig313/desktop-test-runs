//! The steps of [`App::frame`] after its paint. They run the app's code (a hover handler, a reveal
//! handler, an effect of an editor's geometry), and a panic there drops the scene the frame painted:
//! the screen goes on showing the frame before it, so what the paint had settled is taken back here. The
//! host asks for the frame that follows (`framebind-host`, `host/lost_frame.rs`).

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::App;

impl App {
    /// Runs the steps after a frame's paint. `wiped`: a wipe ran before that paint and after the one
    /// before it. When a step panics the frame is lost: the page is to be painted again, and a scene the
    /// renderer gives back is still one from before the wipe. Whether the screen shows a secret is noted
    /// only when the frame is handed over.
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
