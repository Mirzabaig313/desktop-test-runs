//! What the frames leave out while the screen is captured, and the app's choice of it.
//!
//! The app writes its choice into [`Env::hide_in_capture`]. It takes effect at the end of the call
//! into the app that wrote it, before anything more is painted, also when that call panics. A
//! choice that an effect writes while a frame is laid out waits for the next frame. A canvas's
//! paint callback cannot write one: it panics in a debug build, and the choice is lost.

#[cfg(doc)]
use crate::Env;

use super::App;
use crate::CaptureHiding;

#[derive(Debug, Default)]
pub(super) struct Capture {
    captured: bool,
    /// What holds now. It differs from the app's choice while [`Capture::follows`] says so.
    hiding: CaptureHiding,
    /// The next capture hides the secrets also when the app chose [`CaptureHiding::Nothing`], since
    /// it may be one that hid them before: no frame was painted yet, and an earlier run or scene
    /// of the app may have been in it, or none was painted since the end that the system told.
    /// Every painted frame ends this.
    may_go_on: bool,
}

impl Capture {
    /// `start` is the developer's choice, compiled into the app. No user can be talked into it, so
    /// with [`CaptureHiding::Nothing`] there a capture is not taken for one that hid something.
    pub(super) fn new(start: CaptureHiding, chosen: CaptureHiding) -> Capture {
        Capture {
            captured: false,
            hiding: chosen,
            may_go_on: start != CaptureHiding::Nothing,
        }
    }

    /// The system's word changed.
    fn hears(&mut self, captured: bool) {
        self.may_go_on |= self.hides();
        self.captured = captured;
        if captured && self.may_go_on && self.hiding == CaptureHiding::Nothing {
            self.hiding = CaptureHiding::Secrets;
        }
    }

    pub(super) fn painted(&mut self) {
        self.may_go_on = false;
    }

    fn hides(&self) -> bool {
        self.captured && self.hiding != CaptureHiding::Nothing
    }

    /// What holds once the app chose `chosen`. A capture that hides something never shows a secret
    /// before it ends: whoever sees the screen may be the one who asks for the change.
    fn follows(&self, chosen: CaptureHiding) -> CaptureHiding {
        if self.hides() && chosen == CaptureHiding::Nothing {
            CaptureHiding::Secrets
        } else {
            chosen
        }
    }
}

impl App {
    /// Tells the app whether its screen is recorded, mirrored or shared ([`Env::screen_captured`]).
    /// While it is, the paint itself leaves the secrets out of every frame
    /// ([`Env::secrets_hidden`]), whatever a widget does and even if app code panics on the change,
    /// unless [`CaptureHiding::Nothing`] was in force before the capture. A choice of it that no
    /// painted frame followed is not, but for one that was compiled in.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_screen_captured(&mut self, captured: bool) {
        if captured != self.capture.captured {
            self.capture.hears(captured);
        }
        self.hide_secrets(self.capture.hides());
        self.write_if_changed(self.env.screen_captured, captured);
    }

    /// What the app hides in a capture now: its choice ([`Env::hide_in_capture`]), or
    /// [`CaptureHiding::Secrets`] when it chose [`CaptureHiding::Nothing`] during a capture that
    /// hides something. For [`CaptureHiding::App`] the host covers the whole app.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn capture_hiding(&self) -> CaptureHiding {
        self.capture.hiding
    }

    pub(super) fn chosen_hiding(&self) -> CaptureHiding {
        self.rt.enter(|| self.env.hide_in_capture.get_untracked())
    }

    /// Whether the app wrote a choice that does not hold yet. A frame is wanted for it.
    pub(super) fn capture_choice_waits(&self) -> bool {
        self.capture.follows(self.chosen_hiding()) != self.capture.hiding
    }

    /// Makes the app's choice hold. A frame is then wanted if the screen is captured, also when
    /// only the host's cover changes.
    pub(super) fn follow_capture_choice(&mut self) {
        let hiding = self.capture.follows(self.chosen_hiding());
        if std::mem::replace(&mut self.capture.hiding, hiding) != hiding && self.capture.captured {
            self.tree.borrow_mut().paint_dirty = true;
        }
        if self.hide_secrets(self.capture.hides()) {
            self.flush();
        }
    }

    /// Tells the paint first, then the widgets. True when they were not told before, and their
    /// effects wait for a flush.
    fn hide_secrets(&mut self, hidden: bool) -> bool {
        self.tree.borrow_mut().set_hide_secrets(hidden);
        let told = self.env.secrets_hidden;
        self.rt.enter(|| {
            let differs = told.get_untracked() != hidden;
            if differs {
                told.set(hidden);
            }
            differs
        })
    }
}
