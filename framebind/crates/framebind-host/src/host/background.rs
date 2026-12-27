//! The wipe on the move to the background and the purges the host sends its render thread
//! (`App::wipe_text`, `App::release_pictures`, `App::wipe_sensitive`, `RenderThread::purge`).
//! The sequence of the move is [`HostCore::foreground`]'s; these are its steps, and the purge
//! after a lock in app code.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::{Duration, Instant};

use framebind_render::backend::{MAX_PURGE_PRESENTS, Purge};
use framebind_text::unwind::drop_panic_payload;

use super::{AccessibilitySync, HostCore};
use crate::render_thread::RenderThread;

impl HostCore {
    /// Whether frames come: a render thread draws, and the app is not in the background.
    pub fn frames_come(&self) -> bool {
        !self.in_background && self.render.as_ref().is_some_and(RenderThread::is_drawing)
    }

    /// Waits until the render thread has run every purge sent to it, at most `timeout`
    /// ([`RenderThread::wait_for_purges`]): for a platform that refuses GPU work once the shell's call
    /// for the move to the background has returned. True at once without a render thread. A purge that
    /// is later is logged as `background_purge=late`; it still runs, unless the surface goes first.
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

    /// The surface is let go at `at` at the latest: the renderer's waits end by then.
    pub(crate) fn end_renderer_by(&self, at: Instant) {
        if let Some(render) = &self.render {
            render.end_by(at);
        }
    }

    /// After the move to the background, before the surface goes
    /// ([`SurfaceSlot::leave_screen`](crate::surface::SurfaceSlot::leave_screen)): waits at most
    /// `timeout` until the masked frame and the purge have run, and returns whether that frame, the
    /// last one handed over, was committed and the GPU has completed it. False too when the renderer
    /// stopped, which may have been before it took the masked frame. A frame not completed though the
    /// wait ended in time is logged as `background_frame=not_completed`. True with no render thread,
    /// which drew nothing. Whether the frame was displayed is not known here.
    ///
    /// An app that keeps its text gets a purge here, as its move sends none that would wait for the
    /// frame: a detach drops a frame that still waits. It draws the frame again, so the surface's
    /// other images hold no earlier one.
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

    /// The steps of the move to the background that run app code, each whatever the one before did:
    /// the app told, the masked frame drawn, and the tree handed over when the frame did not. The
    /// first panic is returned, for the caller to raise once it has wiped.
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

    /// The steps of the move to the background after the masked frame: the text wipe, the
    /// pictures taken off the GPU (their encoded bytes kept when the app keeps its pictures), a
    /// fresh accessibility adapter, the render thread's spare scenes dropped, one purge that
    /// carries the atlas clear and the picture releases, and the frame block. The purge takes
    /// the place of any a wipe asked for (this one, or one an app effect asked for as the app
    /// left the screen), so one purge goes per move. Without a drawing render thread no purge is
    /// sent: the backend's drop wiped what it held, and the atlas clear stays queued for the
    /// next surface.
    pub(super) fn wipe_for_background(&mut self, accessibility: &mut impl AccessibilitySync) {
        // First: whatever follows, no frame fills the caches again.
        self.in_background = true;
        self.wipe_step(|host| host.app.wipe_text());
        self.wipe_step(|host| {
            host.app.release_pictures(host.keep_pictures_in_background);
            let _ = host.app.take_purge_request();
        });
        self.wipe_step(|_| accessibility.forget_tree());
        self.wipe_step(|host| host.purge_renderer(MAX_PURGE_PRESENTS, false));
    }

    /// Runs one step of the wipe. A panic in it ends here, logged as `background_wipe=panicked`, so the
    /// steps after it still run.
    fn wipe_step(&mut self, step: impl FnOnce(&mut Self)) {
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| step(self))) {
            drop_panic_payload(payload);
            (self.log)("background_wipe=panicked");
        }
    }

    /// Draws the masked frame of the background once more and wipes again, for a host whose
    /// window did not show it at the move ([`HostCore::foreground`]) or has more buffers with an
    /// older frame. The app hears nothing: it stays in the background. An app that keeps its text
    /// ([`AppConfig::keep_text_in_background`](crate::AppConfig::keep_text_in_background)) draws
    /// only a masked frame its window never showed. A panic of app code in the frame goes on once
    /// the wipe is done.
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

    /// Makes the next frame a whole one when the last one handed over never reached the window (a
    /// backend may let go of a frame nobody is shown): the app counts it as drawn, and would
    /// otherwise draw nothing until something changes. Nothing after the background's wipe, which
    /// does the same.
    pub fn repaint_unseen_frame(&mut self) {
        if self.in_background || !self.last_frame_unseen() {
            return;
        }
        // A lock's own request goes on waiting for its frame.
        self.lock_purge_owed |= self.app.take_purge_request();
        self.app.wipe_text();
        let _ = self.app.take_purge_request();
    }

    /// Whether the last frame handed to the renderer is not on screen, or not yet.
    fn last_frame_unseen(&self) -> bool {
        self.presented_frames() < self.submitted_frames()
    }

    /// The move to the background of an app that keeps its text: the text, the scenes and the
    /// frames stay, and the pictures still leave the GPU (their encoded bytes kept when the app
    /// keeps its pictures). When the release queued any step, one purge carries the releases,
    /// presents nothing and keeps the last scene, so staging and the instance ring are wiped and
    /// the next draw of the kept scene finds the pictures' places empty. No purge without a
    /// picture.
    ///
    /// A lock's purge request that still waits (its frame was not handed over) keeps its own
    /// purge: no 0-present purge goes in its place, the releases ride the lock screen's packet,
    /// and [`HostCore::send_lock_purge`] sends the lock's purge after that frame.
    pub(super) fn release_pictures_for_background(&mut self) {
        let lock_waiting = self.app.take_purge_request();
        self.app.release_pictures(self.keep_pictures_in_background);
        // Taken here, so the next frame's lock step does not send a lock purge for the release.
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

    /// Ends the frame block of the background. A purge a wipe asked for while there is not
    /// sent: nothing was drawn since the background's purge, and the adapter is a fresh one.
    pub(super) fn leave_background(&mut self) {
        if std::mem::take(&mut self.in_background) {
            let _ = self.app.take_purge_request();
        }
    }

    /// After a frame: when a wipe in app code (a lock) asked for a purge
    /// ([`App::take_purge_request`](framebind_core::App::take_purge_request)), or one waited
    /// through the text-kept move ([`HostCore::release_pictures_for_background`]), and the frame
    /// after the wipe was `handed_over` (the lock screen, whose packet carries the atlas
    /// clear, the picture releases and then its own glyphs), the accessibility adapter is
    /// replaced by a fresh one, the render thread's spare scenes are dropped, and a purge is
    /// sent that presents the lock screen again into up to [`MAX_PURGE_PRESENTS`] more
    /// swapchain images, so no earlier frame of the app stays in one, and keeps its scene.
    /// Without a drawing render thread no purge is sent; the adapter is replaced.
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
        if drawing && !handed_over {
            return;
        }
        let asked = self.app.take_purge_request();
        let owed = std::mem::take(&mut self.lock_purge_owed);
        if !asked && !owed {
            return;
        }
        accessibility.forget_tree();
        // The lock screen goes into the other swapchain images too, where an older frame of the
        // app would otherwise stay.
        self.purge_renderer(MAX_PURGE_PRESENTS, true);
    }

    /// When a render thread draws: drops its spare scenes, and sends it a purge of `presents`
    /// that keeps the last scene or not, with the uploads waiting (the atlas clear of a wipe
    /// whose frame was not drawn, and the picture releases).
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

    /// When a render thread draws: drops its spare scenes when `drop_spares`, and sends it
    /// `purge` with the uploads waiting in the painter and the image cache put in.
    fn send_purge(&mut self, purge: Purge, drop_spares: bool) {
        if !self.render.as_ref().is_some_and(RenderThread::is_drawing) {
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

/// The first panic of `steps`; the others' payloads are dropped, one whose `Drop` panics leaked.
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
