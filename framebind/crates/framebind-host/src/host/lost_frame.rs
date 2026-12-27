//! A frame in which a panic of the app's code was raised: the screen may show less than the app has, and the
//! shell's guard answers "no next frame", so the host asks for one itself. One rule covers every step of
//! [`HostCore::frame`]: a delivery, a timer, a ticker, an effect, the layout's frame signals, a canvas, a
//! handler after the paint, and the accessibility build after the frame was handed over.
//!
//! It is one try. A frame that panics too, whichever step it was, uses the try up and the page rests, so an
//! app that panics in every frame does not spin; what was not drawn stays dirty, and the next event, timer or
//! frame draws it. A frame without a panic, one that draws nothing included, gives the next loss its own try.
//!
//! A lost frame leaves the one before it on the screen. That must not be when it was to take a secret off it:
//! the first frame after a wipe the app asked for (a lock) and the first one after a capture began that hides
//! something. An empty page in the page's colour goes to the renderer in its place, at once
//! ([`HostCore::blank_for_lost_frame`]), with the lock's purge behind it, and the next frame the app
//! draws takes its place. Until then touches still reach the page of before, unseen under the empty one, as
//! under any lost frame: the hit list is the last completed frame's.
//! The desktop shells close the window after a panic and draw no other frame.

use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_core::Rgba;
use framebind_render::backend::FramePacket;
use framebind_render::scene::Scene;

use super::{AccessibilitySync, HostCore};
use crate::render_thread::RenderThread;

/// Whether a frame that panicked is followed by another by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Retry {
    /// The last frame did not panic.
    #[default]
    No,
    /// The frame at this time did: another is due.
    Due(i64),
    /// That other one began. When it panics too it asks for no third.
    Tried,
}

impl Retry {
    /// When the other frame is due: at once, as the time is past.
    pub(super) fn due_ns(self) -> Option<i64> {
        match self {
            Retry::Due(at) => Some(at),
            Retry::No | Retry::Tried => None,
        }
    }
}

impl HostCore {
    /// [`HostCore::frame_and_fonts`], with a panic of the app's code returned, for the caller to raise once
    /// it has done what must follow the frame. [`HostCore::next_deadline_ns`] asks for another frame then,
    /// one time.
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
        if drawn.is_err() && self.submitted_frames() == handed_over {
            self.blank_for_lost_frame();
        }
        drawn
    }

    /// Hands over an empty page in the last frame's colour when the frame that was just lost was to take a
    /// secret off the screen. The app is not told: it still owes its frame, and draws all of it.
    fn blank_for_lost_frame(&mut self) {
        // The request goes on waiting, for the purge that follows this page.
        self.lock_purge_owed |= self.app.take_purge_request();
        let captured = self.capture.is_unmasked(self.submitted_frames());
        if !(self.lock_purge_owed || captured) {
            return;
        }
        let clear = self.page_clear.unwrap_or(Rgba(0, 0, 0, 255));
        let uploads = self.uploads_to_send();
        if let Some(render) = self.render.as_ref().filter(|r| RenderThread::is_drawing(r)) {
            render.submit_at(FramePacket::new(Scene::default(), uploads, clear), None);
        }
    }
}
