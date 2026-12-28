//! Screen capture (a recording, a mirrored screen, a call), and the frames that may show a secret
//! from before it.

use super::HostCore;
use crate::CaptureHiding;
// For the doc links.
#[cfg(doc)]
use crate::AppConfig;

#[derive(Debug, Default)]
pub(super) struct Capture {
    captured: bool,
    /// What the app hid at the last frame that was tried. The app may have changed it since.
    hiding: CaptureHiding,
    /// The last frame handed over with its secrets in it, 0 for none. Until a later one is shown,
    /// the screen may show a secret.
    last_unmasked: u64,
}

impl Capture {
    /// Notes that frame `number` was handed over.
    pub(super) fn handed_over(&mut self, number: u64, hides_secrets: bool) {
        if !hides_secrets {
            self.last_unmasked = number;
        }
    }
}

impl HostCore {
    /// Whether the screen is recorded, mirrored or shared
    /// ([`Env::screen_captured`](framebind_core::Env::screen_captured)). While it is, frames leave
    /// the app's secrets out, unless the app chose [`CaptureHiding::Nothing`]. Returns true if it
    /// changed, and the caller then draws a frame at once.
    pub fn screen_captured(&mut self, captured: bool) -> bool {
        if captured == self.capture.captured {
            return false;
        }
        self.capture.captured = captured;
        self.app.set_screen_captured(captured);
        true
    }

    /// What the app hides in a capture now ([`App::capture_hiding`]). It starts with
    /// [`AppConfig::hide_in_capture`], and the app may change it in any call. For
    /// [`CaptureHiding::App`] the shell covers the whole app.
    ///
    /// [`App::capture_hiding`]: framebind_core::App::capture_hiding
    pub fn capture_hiding(&self) -> CaptureHiding {
        self.app.capture_hiding()
    }

    /// The number of the last frame that was handed over with its secrets in it, 0 for none.
    pub fn last_unmasked_frame(&self) -> u64 {
        self.capture.last_unmasked
    }

    /// Whether the frames hide something now, and the screen still shows one from before.
    pub(super) fn may_show_unmasked(&self) -> bool {
        self.capture.captured
            && self.capture_hiding() != CaptureHiding::Nothing
            && self.submitted_frames() <= self.capture.last_unmasked
    }

    /// A frame was tried, so what the app chose before it needs no other one.
    pub(super) fn note_capture_choice(&mut self) {
        self.capture.hiding = self.app.capture_hiding();
    }

    /// When a frame is due for a choice made during a capture that no frame followed yet: now. The
    /// call that made it may have panicked, or nothing draws and only the shell's cover follows.
    pub(super) fn capture_choice_due_ns(&self) -> Option<i64> {
        let new = self.capture.captured && self.capture.hiding != self.app.capture_hiding();
        new.then(|| self.last_frame_ns.max(self.last_touch_ns))
    }
}
