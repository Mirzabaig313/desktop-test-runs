//! What happens after a panic of the app's code during a frame.
//!
//! The host asks for one more frame by itself. If that one panics too it stops, so that an app that
//! panics in every frame does not spin. What was not drawn stays dirty until the next event or
//! timer.
//!
//! A lost frame leaves the previous one on screen. If the lost frame was to hide a secret (after a
//! lock, when a capture began, or when the app chose to hide more in one), an empty page is handed
//! over in its place ([`HostCore::blank_for_lost_frame`]). Touches still reach the page of the last
//! completed frame until then.

use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_core::Rgba;
use framebind_render::backend::FramePacket;
use framebind_render::scene::Scene;

use super::{AccessibilitySync, HostCore};
use crate::render_thread::RenderThread;

/// Whether another frame follows one that panicked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Retry {
    /// The last frame did not panic.
    #[default]
    No,
    /// The frame at this time panicked, and another one is due.
    Due(i64),
    /// The other one began. No third follows.
    Tried,
}

impl Retry {
    pub(super) fn due_ns(self) -> Option<i64> {
        match self {
            Retry::Due(at) => Some(at),
            Retry::No | Retry::Tried => None,
        }
    }
}

impl HostCore {
    /// [`HostCore::frame_and_fonts`], returning a panic of the app's code for the caller to raise
    /// later. After one, [`HostCore::next_deadline_ns`] asks for another frame once.
    pub(super) fn try_frame(
        &mut self,
        now_ns: i64,
        accessibility: &mut impl AccessibilitySync,
        desired_present_ns: Option<u64>,
    ) -> std::thread::Result<bool> {
        let is_retry = self.retry != Retry::No;
        let handed_over = self.submitted_frames();
        let drawn = catch_unwind(AssertUnwindSafe(|| {
            self.frame_and_fonts(now_ns, accessibility, desired_present_ns)
        }));
        self.retry = match (&drawn, is_retry) {
            (Ok(_), _) => Retry::No,
            (Err(_), false) => Retry::Due(now_ns),
            (Err(_), true) => Retry::Tried,
        };
        if drawn.is_err() {
            self.note_capture_choice();
            if self.submitted_frames() == handed_over {
                self.blank_for_lost_frame();
            }
        }
        drawn
    }

    /// Hands over an empty page if the lost frame was to hide a secret. The app is not told: it
    /// still owes a full frame.
    fn blank_for_lost_frame(&mut self) {
        // Kept for the purge that follows this page.
        self.lock_purge_owed |= self.app.take_purge_request();
        if !(self.lock_purge_owed || self.may_show_unmasked()) {
            return;
        }
        let clear = self.page_clear.unwrap_or(Rgba(0, 0, 0, 255));
        let uploads = self.uploads_to_send();
        if let Some(render) = self.render.as_ref().filter(|r| RenderThread::is_drawing(r)) {
            render.submit_at(FramePacket::new(Scene::default(), uploads, clear), None);
        }
    }
}
