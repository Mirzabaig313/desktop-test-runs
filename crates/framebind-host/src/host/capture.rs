//! The capture of the screen (a recording, a mirrored screen, a call), as the platform tells of it, and what
//! the app hides then.

use super::HostCore;
use crate::app_config::CaptureHiding;
// Named only by the doc links.
#[cfg(doc)]
use crate::AppConfig;

/// Whether the screen is captured, and what the app hides then.
#[derive(Debug)]
pub(super) struct Capture {
    captured: bool,
    hiding: CaptureHiding,
    /// In a capture that hides something, the number of the last frame handed over before it: the screen
    /// may show a secret until a later one is.
    shown_before: Option<u64>,
}

impl Capture {
    /// No capture runs.
    pub(super) fn new(hiding: CaptureHiding) -> Self {
        Self {
            captured: false,
            hiding,
            shown_before: None,
        }
    }

    /// Whether the screen shows a frame of before a capture that hides something, when `handed_over` is
    /// the number of the last one.
    pub(super) fn is_unmasked(&self, handed_over: u64) -> bool {
        self.shown_before
            .is_some_and(|before| handed_over <= before)
    }
}

impl HostCore {
    /// Whether the system says that the screen is recorded, mirrored or shared
    /// ([`Env::screen_captured`](framebind_core::Env::screen_captured)). While it is, every frame made
    /// after this call leaves the app's secrets out, unless the app chose
    /// [`CaptureHiding::Nothing`]. With [`CaptureHiding::App`] too: a cover is the shell's, and the
    /// frames under it hold no secret either. Only a change reaches the app. Returns true when it
    /// changed; the caller then draws a frame at once. When a panic of the app's code takes that frame, an
    /// empty page goes in its place (`lost_frame.rs`).
    pub fn screen_captured(&mut self, captured: bool) -> bool {
        if captured == self.capture.captured {
            return false;
        }
        self.capture.captured = captured;
        let hides = captured && self.capture.hiding != CaptureHiding::Nothing;
        self.capture.shown_before = hides.then(|| self.submitted_frames());
        // The secrets first: the app hears of a capture in which they are hidden already.
        self.app.set_secrets_hidden(hides);
        self.app.set_screen_captured(captured);
        true
    }

    /// What the app hides while the screen is captured ([`AppConfig::hide_in_capture`]). With
    /// [`CaptureHiding::App`] a shell with a cover puts it over the whole app for that time.
    pub fn capture_hiding(&self) -> CaptureHiding {
        self.capture.hiding
    }
}
