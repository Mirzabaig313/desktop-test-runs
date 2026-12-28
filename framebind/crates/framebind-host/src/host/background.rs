//! The steps of the move to the background ([`HostCore::foreground`]), and the purge after a lock.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::{Duration, Instant};

use framebind_render::backend::{MAX_PURGE_PRESENTS, Purge};
use framebind_text::unwind::drop_panic_payload;

use super::{AccessibilitySync, HostCore};

impl HostCore {
    /// Whether frames are drawn: there is a drawing render thread and the app is not in the
    /// background.
    pub fn frames_come(&self) -> bool {
        !self.in_background && self.is_drawing()
    }

    /// Waits up to `timeout` until the render thread has run every purge
    /// ([`wait_for_purges`](crate::render_thread::RenderThread::wait_for_purges)). For a platform
    /// that refuses GPU work once the shell's call has returned. A late purge is logged, and still
    /// runs unless the surface goes first.
    pub fn wait_for_purges(&self, timeout: Duration) -> bool {
        let ran = self
            .render
            .as_ref()
            .is_none_or(|render| render.wait_for_purges(timeout));
        if !ran {
            (self.log)("background_purge=late");
        }
        ran
    }

    /// Ends the renderer's waits by `at`, when the surface is released.
    pub(crate) fn end_renderer_by(&self, at: Instant) {
        if let Some(render) = &self.render {
            render.end_by(at);
        }
    }

    /// Waits up to `timeout` for the masked frame and the purge, before the surface is released
    /// ([`SurfaceSlot::leave_screen`](crate::surface::SurfaceSlot::leave_screen)). True if the GPU
    /// completed the masked frame, or if there is no renderer. That does not mean that the frame
    /// was displayed.
    ///
    /// An app that keeps its text gets its purge here, so that the frame is not dropped with the
    /// surface and no other swapchain image keeps an older one.
    pub(crate) fn finish_masked_frame(&mut self, timeout: Duration) -> bool {
        if self.keep_text_in_background {
            self.purge_renderer(MAX_PURGE_PRESENTS, true);
        }
        let ran = self.wait_for_purges(timeout);
        let completed = self.render.as_ref().is_none_or(|render| {
            ran && render.is_drawing() && self.progress.presented() >= self.progress.submitted()
        });
        if ran && !completed {
            (self.log)("background_frame=not_completed");
        }
        completed
    }

    /// The steps of the move that run app code. Each runs even if an earlier one panicked. Returns
    /// the first panic, to be raised after the wipe.
    pub(super) fn mask_for_background(
        &mut self,
        accessibility: &mut impl AccessibilitySync,
    ) -> std::thread::Result<()> {
        let told = catch_unwind(AssertUnwindSafe(|| self.app.set_foreground(false)));
        let before = accessibility.trees_built();
        let drawn = catch_unwind(AssertUnwindSafe(|| {
            if self.keep_text_in_background {
                self.frame(self.last_frame_ns, accessibility);
            } else {
                self.frame_and_fonts(self.last_frame_ns, accessibility, None);
            }
        }));
        let handed_over = catch_unwind(AssertUnwindSafe(|| {
            if accessibility.trees_built() == before {
                accessibility.update(&mut self.app, self.density);
            }
        }));
        first_panic([told, drawn, handed_over])
    }

    /// The wipe after the masked frame. One purge carries everything. Without a drawing render
    /// thread none is needed, since the backend's drop wiped what it held.
    pub(super) fn wipe_for_background(&mut self, accessibility: &mut impl AccessibilitySync) {
        // First, so that no frame can fill the caches again.
        self.in_background = true;
        self.wipe_step(|host| host.app.wipe_text());
        self.wipe_step(|host| {
            host.app.release_pictures(host.keep_pictures_in_background);
            let _ = host.app.take_purge_request();
        });
        self.wipe_step(|_| accessibility.forget_tree());
        self.wipe_step(|host| host.purge_renderer(MAX_PURGE_PRESENTS, false));
    }

    /// Runs one step of the wipe. A panic is logged and the next steps still run.
    fn wipe_step(&mut self, step: impl FnOnce(&mut Self)) {
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| step(self))) {
            drop_panic_payload(payload);
            (self.log)("background_wipe=panicked");
        }
    }

    /// Draws the masked frame again and wipes again, for a window that did not show it or that has
    /// more buffers. The app is not told. If the app keeps its text, this only draws a masked frame
    /// that was never shown. A panic of app code goes on after the wipe.
    pub fn show_masked_frame(&mut self, accessibility: &mut impl AccessibilitySync) {
        let drawn = if std::mem::take(&mut self.in_background) {
            // The wipe dropped every layout, so this is a whole frame.
            let drawn = self.try_frame(self.last_frame_ns, accessibility, None);
            self.wipe_for_background(accessibility);
            drawn
        } else if self.last_frame_unseen() {
            self.repaint_unseen_frame();
            self.try_frame(self.last_frame_ns, accessibility, None)
        } else {
            return;
        };
        if let Err(panic) = drawn {
            resume_unwind(panic);
        }
    }

    /// Makes the next frame a full one if the last one never reached the window. The app counts
    /// that one as drawn and would otherwise draw nothing until something changes.
    pub fn repaint_unseen_frame(&mut self) {
        if self.in_background || !self.last_frame_unseen() {
            return;
        }
        // A lock's own request keeps waiting for its frame.
        self.lock_purge_owed |= self.app.take_purge_request();
        self.app.wipe_text();
        let _ = self.app.take_purge_request();
    }

    fn last_frame_unseen(&self) -> bool {
        self.presented_frames() < self.submitted_frames()
    }

    /// The move to the background for an app that keeps its text: only the pictures leave the GPU.
    /// One purge without presents carries their releases and wipes the staging memory.
    ///
    /// If a lock's purge still waits for its frame, the releases go with that frame, and
    /// [`HostCore::send_lock_purge`] sends the lock's purge after it.
    pub(super) fn release_pictures_for_background(&mut self) {
        let lock_waiting = self.app.take_purge_request();
        self.app.release_pictures(self.keep_pictures_in_background);
        // Taken here, or the next frame would send a lock's purge for it.
        let released = self.app.take_purge_request();
        if lock_waiting {
            self.lock_purge_owed = true;
        } else if released {
            self.send_purge(
                Purge {
                    presents: 0,
                    keep_last: true,
                    ..Purge::default()
                },
                false,
            );
        }
    }

    /// A purge requested in the background is dropped, as nothing was drawn there.
    pub(super) fn leave_background(&mut self) {
        if std::mem::take(&mut self.in_background) {
            let _ = self.app.take_purge_request();
        }
    }

    /// Sends the purge that a wipe in app code (a lock) asked for, once the frame after the wipe
    /// was handed over. It presents the lock screen into the other swapchain images too, so that
    /// none keeps an older frame. The accessibility adapter is replaced as well.
    ///
    /// If no frame was handed over it waits, so as not to keep a scene from before the wipe.
    pub(super) fn send_lock_purge(
        &mut self,
        handed_over: bool,
        accessibility: &mut impl AccessibilitySync,
    ) {
        if self.is_drawing() && !handed_over {
            return;
        }
        let asked = self.app.take_purge_request();
        let owed = std::mem::take(&mut self.lock_purge_owed);
        if !asked && !owed {
            return;
        }
        accessibility.forget_tree();
        self.purge_renderer(MAX_PURGE_PRESENTS, true);
    }

    fn purge_renderer(&mut self, presents: u32, keep_last: bool) {
        self.send_purge(
            Purge {
                presents,
                keep_last,
                ..Purge::default()
            },
            true,
        );
    }

    /// Sends `purge` with all waiting uploads, if a render thread draws.
    fn send_purge(&mut self, purge: Purge, drop_spares: bool) {
        if !self.is_drawing() {
            return;
        }
        let uploads = self.uploads_to_send();
        let Some(render) = self.render.as_ref() else {
            return;
        };
        if drop_spares {
            render.drop_spare_scenes();
        }
        render.purge(Purge { uploads, ..purge });
    }
}

/// Returns the first panic and drops the payloads of the others.
fn first_panic<const N: usize>(steps: [std::thread::Result<()>; N]) -> std::thread::Result<()> {
    let mut first = Ok(());
    for step in steps {
        if first.is_ok() {
            first = step;
        } else if let Err(later) = step {
            drop_panic_payload(later);
        }
    }
    first
}
