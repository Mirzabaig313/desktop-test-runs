//! The steps of [`App::frame`] after its paint. They run the app's code (a hover handler, a reveal
//! handler, an effect of an editor's geometry), and a panic there drops the scene the frame painted:
//! the screen goes on showing the frame before it, so what the paint had settled is taken back here.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::App;

/// Whether a frame that was lost after its paint is drawn again by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Redraw {
    /// No frame was lost since the last one handed over.
    #[default]
    No,
    /// The one drawn at this time was lost: another is due.
    Due(i64),
    /// That other one began. Lost too, it asks for no third, so an app that panics in every frame rests.
    Tried,
}

impl Redraw {
    /// A frame begins.
    pub(super) fn begin(&mut self) {
        if matches!(self, Redraw::Due(_)) {
            *self = Redraw::Tried;
        }
    }

    /// When a lost frame is drawn again.
    pub(super) fn due_ns(self) -> Option<i64> {
        match self {
            Redraw::Due(at) => Some(at),
            Redraw::No | Redraw::Tried => None,
        }
    }

    /// The frame at `now_ns` was lost.
    fn lost(&mut self, now_ns: i64) {
        if *self == Redraw::No {
            *self = Redraw::Due(now_ns);
        }
    }
}

impl App {
    /// Runs the steps after the paint of the frame at `now_ns`. `wiped`: a wipe ran before that paint
    /// and after the one before it. When a step panics the frame is lost: the page is to be painted
    /// again, once by itself ([`Redraw`]), and a scene the renderer gives back is still one from before
    /// the wipe. Whether the screen shows a secret is noted only when the frame is handed over.
    pub(super) fn after_paint(&mut self, now_ns: i64, wiped: bool) {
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
            self.redraw.lost(now_ns);
            resume_unwind(panic);
        }
        self.redraw = Redraw::No;
    }
}
