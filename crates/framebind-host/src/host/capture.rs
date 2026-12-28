//! Screen capture (a recording, a mirrored screen, a call), and what the app hides then.

use super::HostCore;
use crate::app_config::CaptureHiding;
// For the doc links.
#[cfg(doc)]
use crate::AppConfig;

#[derive(Debug)]
pub(super) struct Capture {
    captured: bool,
    hiding: CaptureHiding,
    /// The last frame handed over before a capture that hides something. Until a later one is
    /// shown, the screen may show a secret.
    shown_before: Option<u64>,
}

impl Capture {
    pub(super) fn new(hiding: CaptureHiding) -> Self {
        Self {
            captured: false,
            hiding,
            shown_before: None,
        }
    }

    /// Whether the screen still shows a frame from before such a capture. `handed_over` is the
    /// number of the last frame.
    pub(super) fn is_unmasked(&self, handed_over: u64) -> bool {
        self.shown_before
            .is_some_and(|before| handed_over <= before)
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
        let hides = captured && self.capture.hiding != CaptureHiding::Nothing;
        self.capture.shown_before = hides.then(|| self.submitted_frames());
        // Hidden first, so that the app never sees a capture with secrets still shown.
        self.app.set_secrets_hidden(hides);
        self.app.set_screen_captured(captured);
        true
    }

    /// What the app hides in a capture ([`AppConfig::hide_in_capture`]). For [`CaptureHiding::App`]
    /// the shell covers the whole app.
    pub fn capture_hiding(&self) -> CaptureHiding {
        self.capture.hiding
    }
}
