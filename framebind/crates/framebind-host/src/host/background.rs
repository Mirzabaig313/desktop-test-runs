//! The wipe on the move to the background and the purges the host sends its render thread
//! (`App::wipe_sensitive`, `RenderThread::purge`). The sequence of the move is
//! [`HostCore::foreground`]'s; these are its steps, and the purge after a lock in app code.

use framebind_render::backend::{MAX_PURGE_PRESENTS, Purge};

use super::{AccessibilitySync, HostCore};
use crate::render_thread::RenderThread;

impl HostCore {
    /// Whether frames come: a render thread draws, and the app is not in the background.
    pub fn frames_come(&self) -> bool {
        !self.in_background && self.render.as_ref().is_some_and(RenderThread::is_drawing)
    }

    /// The steps of the move to the background after the masked frame: the wipe, a fresh
    /// accessibility adapter, the render thread's spare scenes dropped, one purge, and the
    /// frame block. The purge takes the place of any a wipe asked for (this one, or one an
    /// app effect asked for as the app left the screen), so one purge goes per move. Without a
    /// drawing render thread no purge is sent: the backend's drop wiped what it held, and the
    /// atlas clear stays queued for the next surface.
    pub(super) fn wipe_for_background(&mut self, accessibility: &mut impl AccessibilitySync) {
        self.app.wipe_sensitive();
        let _ = self.app.take_purge_request();
        accessibility.forget_tree();
        self.in_background = true;
        self.purge_renderer(MAX_PURGE_PRESENTS, false);
    }

    /// Ends the frame block of the background. A purge a wipe asked for while there is not
    /// sent: nothing was drawn since the background's purge, and the adapter is a fresh one.
    pub(super) fn leave_background(&mut self) {
        if std::mem::take(&mut self.in_background) {
            let _ = self.app.take_purge_request();
        }
    }

    /// After a frame: when a wipe in app code (a lock) asked for a purge
    /// ([`App::take_purge_request`](framebind_core::App::take_purge_request)), and the frame
    /// after the wipe was `handed_over` (the lock screen, whose packet carries the atlas
    /// clear and then its own glyphs), the accessibility adapter is replaced by a fresh one,
    /// the render thread's spare scenes are dropped, and a purge is sent that presents the lock
    /// screen again into up to [`MAX_PURGE_PRESENTS`] more swapchain images, so no earlier frame
    /// of the app stays in one, and keeps its scene. Without a drawing render thread no purge is
    /// sent; the adapter is replaced.
    ///
    /// The wait for a handed-over frame is defensive: after a wipe the next frame always
    /// repaints, as every text is laid out again, so a request found with no frame handed over
    /// is not expected. It waits for the next frame rather than keep a scene drawn before the
    /// wipe.
    pub(super) fn send_lock_purge(
        &mut self,
        handed_over: bool,
        accessibility: &mut impl AccessibilitySync,
    ) {
        let drawing = self.render.as_ref().is_some_and(RenderThread::is_drawing);
        if (drawing && !handed_over) || !self.app.take_purge_request() {
            return;
        }
        accessibility.forget_tree();
        // The maintainer's decision (2026-12-05): the lock screen goes into the other swapchain
        // images too, where an older frame of the vault would otherwise stay.
        self.purge_renderer(MAX_PURGE_PRESENTS, true);
    }

    /// When a render thread draws: drops its spare scenes, and sends it a purge of `presents`
    /// that keeps the last scene or not, with the uploads waiting in the painter (the atlas
    /// clear of a wipe whose frame was not drawn).
    fn purge_renderer(&mut self, presents: u32, keep_last: bool) {
        let Some(render) = self.render.as_ref().filter(|r| r.is_drawing()) else {
            return;
        };
        render.drop_spare_scenes();
        let uploads = self.app.text_painter_mut().take_uploads();
        render.purge(Purge {
            uploads,
            presents,
            keep_last,
        });
    }
}
