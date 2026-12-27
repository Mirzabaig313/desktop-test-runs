//! When the shell's privacy cover is up, and when a renderer that stopped is replaced: the decisions
//! alone, with no UIKit in them. The shell's cover is an opaque window over the app
//! (`PrivacyCover.swift`); it asks here at each move of the scene and after each frame.
//! It builds for the tests of every target, so they run without a Mac.
//!
//! - **Up** while the scene is not active. It waits for no frame: the return puts a fresh layer in the
//!   place of the one that may hold a picture from before the trip, and only then says that the app is
//!   shown ([`PrivacyCover::returned`]). Until its first frame the fresh layer is the page's colour.
//! - **An app that opts out** has it only from the move to the background until the return, and only when
//!   the picture the system keeps could show a secret: the page shows one at that move, showed one while
//!   the scene was inactive before it, lost one so shortly before that the glass may show it still
//!   ([`LINGERS`]), or shows one in the masked frame; or that frame was not completed. The masked frame
//!   alone is no help: an iPhone takes its picture before that frame is on the screen. A secret that is a
//!   plain shape for a capture is not one the page shows; the frame before it was one, and lingers.
//! - **An app that hides all of itself in a capture** (`CaptureHiding::App`) has it for as long as the
//!   screen is recorded or mirrored, whatever the scene does and whatever it chose for the scene that is
//!   not active. An app that hides its secrets alone, the default, has no cover for it.
//! - **A capture that starts while the cover is up** (from Control Centre, for one) keeps it up until the
//!   page under it is on the display with its secrets hidden ([`PrivacyCover::frame_asked`]): the layer may
//!   still show a secret when the scene is active again. [`MAX_MASKING_NS`] ends that for a renderer that
//!   draws, so nobody is locked out.
//! - **A renderer that stopped before it committed a frame without the secrets of a capture** leaves the
//!   frame of before on the layer, and no other comes: the cover goes up, in front of the user too, and
//!   the wait has no end but the frames of a new renderer or the end of the capture.
//! - **A renderer that stopped** (the system refused its work, Metal did not start) is replaced by one
//!   attach for each time the scene is active.

use std::time::Duration;

use framebind_host::CaptureHiding;

use crate::codes::{
    COVER_ATTACH, COVER_CAPTURED, COVER_EVENT_ACTIVE, COVER_EVENT_BACKGROUND, COVER_EVENT_FRAME,
    COVER_EVENT_INACTIVE, COVER_UP,
};

/// How long after the frame that took a secret off the page the glass may still show it: a committed frame
/// waits for its turn on the display, and the main thread may tell of the scene's moves late. A cover too
/// many is the right side.
pub(crate) const LINGERS: Duration = Duration::from_secs(1);

/// The longest the cover waits for the masked frames of a capture while the renderer draws, from the first
/// frame asked for after it: as long as a layer that hands out no drawable holds a frame up.
pub(crate) const MAX_MASKING_NS: i64 = 1_000_000_000;

/// The masked frames of a capture that the cover waits for.
#[derive(Clone, Copy, Debug)]
struct Masking {
    /// The last frame handed over before the capture: every later one is masked.
    after: u64,
    /// The first of those the renderer was seen to have committed.
    committed: Option<u64>,
    /// The time of the first frame asked for, while the renderer draws.
    since: Option<i64>,
}

impl Masking {
    fn after(after: u64) -> Self {
        Self {
            after,
            committed: None,
            since: None,
        }
    }
}

/// What the scene did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoverEvent {
    /// It is no longer active: a system dialog, Control Centre, the app switcher.
    Inactive,
    /// It entered the background, and the layer is about to go.
    Background,
    /// It is active again.
    Active,
    /// A frame was drawn, or was asked for and had nothing to draw.
    Frame,
}

impl CoverEvent {
    /// The event a `COVER_EVENT_*` code names.
    pub(crate) fn of(code: i32) -> Option<CoverEvent> {
        match code {
            COVER_EVENT_INACTIVE => Some(CoverEvent::Inactive),
            COVER_EVENT_BACKGROUND => Some(CoverEvent::Background),
            COVER_EVENT_ACTIVE => Some(CoverEvent::Active),
            COVER_EVENT_FRAME => Some(CoverEvent::Frame),
            _ => None,
        }
    }
}

/// What the host knows of the renderer when an event comes.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RendererState {
    /// A layer is attached and its renderer draws.
    pub(crate) alive: bool,
    /// The app is in the background, where no layer is attached.
    pub(crate) away: bool,
    /// The last frame painted a secret (`App::shows_secret`).
    pub(crate) secret: bool,
    /// The time of the event, on a clock that only goes forward.
    pub(crate) at: Duration,
    /// The number of the last frame handed to the renderer.
    pub(crate) submitted: u64,
    /// The number of the newest frame it committed, also when it has stopped since.
    pub(crate) committed: u64,
}

/// The frame that took the last secret off the page.
#[derive(Clone, Copy, Debug)]
struct Hidden {
    /// When the cover heard of it: at the event right after that frame.
    at: Duration,
    /// Its number, or a later one.
    frame: u64,
}

impl Hidden {
    /// The glass may show the frame before it still. A renderer that stopped may never have drawn it.
    fn lingers(self, renderer: &RendererState) -> bool {
        renderer.at.saturating_sub(self.at) < LINGERS
            || !renderer.alive
            || renderer.committed < self.frame
    }
}

/// What the shell and the host do after an event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CoverAnswer {
    /// The cover is up.
    pub(crate) up: bool,
    /// The shell attaches the layer again: the renderer stopped, or none was made.
    pub(crate) attach: bool,
    /// The screen is captured and the app hides all of itself.
    pub(crate) captured: bool,
}

impl CoverAnswer {
    /// The `COVER_*` bits of `framebind_host_cover`'s answer.
    pub(crate) fn bits(self) -> i32 {
        let up = if self.up { COVER_UP } else { 0 };
        let attach = if self.attach { COVER_ATTACH } else { 0 };
        let captured = if self.captured { COVER_CAPTURED } else { 0 };
        up | attach | captured
    }
}

/// The cover of one scene. A new one is of an active scene: the cover is not up at the start.
#[derive(Debug, Default)]
pub(crate) struct PrivacyCover {
    inactive: bool,
    /// The scene entered the background, and has not returned.
    away: bool,
    /// The page showed a secret since the scene stopped being active.
    secret: bool,
    /// The page showed a secret at the last event.
    shown: bool,
    /// The frame that took the last secret away, since the layer is a fresh one.
    hidden: Option<Hidden>,
    /// The screen is captured and the app hides all of itself.
    captured: bool,
    /// Whether the last answer was "up".
    up: bool,
    /// The system says that the screen is captured, whatever the app hides.
    heard: bool,
    /// In a capture that hides something: the last frame handed over before it, until a later one was seen
    /// committed or the layer is a fresh one.
    unmasked_until: Option<u64>,
    /// The masked frames the cover waits for.
    masking: Option<Masking>,
    /// The layer may show a frame before the masked one.
    unmasked: bool,
    /// An attach was made for this show of the app: with none, the shell has no layout yet, and the
    /// first one attaches.
    made: bool,
    /// The last answer asked for an attach, and none came since.
    asked: bool,
    /// The attach asked for in this activation was made.
    tried: bool,
}

impl PrivacyCover {
    /// The layer is about to go for the background, and nothing says yet that its masked frame came.
    /// Returns what [`Self::masked`] takes. A panic on the way leaves the cover up.
    pub(crate) fn leaving(&mut self) -> bool {
        self.made = false;
        self.away = true;
        std::mem::replace(&mut self.unmasked, true)
    }

    /// The masked frame was completed. `before` is [`Self::leaving`]'s answer: a layer that already
    /// held an unmasked frame, with no return since, may hold it still.
    pub(crate) fn masked(&mut self, before: bool) {
        self.unmasked = before;
    }

    /// The last frame before the layer goes was painted, with a `secret` or without. The system's
    /// picture may be of that frame or of the one before it.
    pub(crate) fn drew(&mut self, secret: bool) {
        self.secret |= secret;
    }

    /// The app is shown again, on a fresh layer: nothing of before the trip is under the cover.
    pub(crate) fn returned(&mut self) {
        self.unmasked = false;
        self.away = false;
        self.secret = false;
        self.shown = false;
        self.hidden = None;
        self.unmasked_until = None;
        self.masking = None;
    }

    /// The shell attaches a layer, whether or not a renderer starts.
    pub(crate) fn attaching(&mut self) {
        self.made = true;
        self.tried |= std::mem::take(&mut self.asked);
    }

    /// Whether the cover is up; `always` is false for an app that opted out.
    pub(crate) fn is_up(&self, always: bool) -> bool {
        self.unmasked
            || self.captured
            || self.masking.is_some()
            || (always && self.inactive)
            || (self.away && self.secret)
    }

    /// Whether the glass may show a secret at an event: the page has one, or lost it a moment ago. It
    /// notes the frame that took it away.
    fn may_show_secret(&mut self, renderer: &RendererState) -> bool {
        if renderer.secret {
            self.hidden = None;
        } else if self.shown {
            self.hidden = Some(Hidden {
                at: renderer.at,
                frame: renderer.submitted,
            });
        }
        self.shown = renderer.secret;
        renderer.secret || self.hidden.is_some_and(|hidden| hidden.lingers(renderer))
    }

    /// The system says whether the screen is captured, and the app hides `hiding` then. `submitted` is the
    /// number of the last frame handed to the renderer. False when it was told so before. The shell asks
    /// for the answer with the next event.
    pub(crate) fn capture(
        &mut self,
        captured: bool,
        hiding: CaptureHiding,
        submitted: u64,
    ) -> bool {
        if captured == self.heard {
            return false;
        }
        self.heard = captured;
        self.captured = captured && hiding == CaptureHiding::App;
        // Away, the layer goes: the return brings a fresh one, with masked frames alone.
        let masks = captured && hiding != CaptureHiding::Nothing && !self.away;
        self.unmasked_until = masks.then_some(submitted);
        self.masking = (masks && self.up).then(|| Masking::after(submitted));
        true
    }

    /// Whether the cover waits for masked frames: a frame that is asked for is then drawn, also when nothing
    /// changed. More are asked for only while the wait has an end ([`Self::masking_ends_ns`]).
    pub(crate) fn is_masking(&self) -> bool {
        self.masking.is_some()
    }

    /// When the wait for masked frames ends at the latest, on the frame clock: a frame is asked for then,
    /// also when a panic of the app's code ended the ones before.
    pub(crate) fn masking_ends_ns(&self) -> Option<i64> {
        let since = self.masking?.since?;
        Some(since.saturating_add(MAX_MASKING_NS))
    }

    /// A frame was asked for at `now_ns`, and `presented` is the number of the newest one the renderer
    /// committed, `u64::MAX` for a renderer that does not draw.
    ///
    /// The second masked frame committed ends the wait. The layer has two drawables
    /// (`MAX_DRAWABLES`) and gives one back only once another is on the display in its place: the second
    /// masked frame got the drawable the last frame with a secret was in, so the first masked one shows.
    pub(crate) fn frame_asked(&mut self, now_ns: i64, presented: u64) {
        let Some(masking) = &mut self.masking else {
            return;
        };
        if self.made && presented == u64::MAX {
            // It stopped: the layer keeps what it holds until another renderer draws.
            masking.since = None;
            return;
        }
        let since = *masking.since.get_or_insert(now_ns);
        let is_new =
            presented != u64::MAX && presented > masking.committed.unwrap_or(masking.after);
        let shows = is_new && masking.committed.replace(presented).is_some();
        if shows || now_ns.saturating_sub(since) >= MAX_MASKING_NS {
            self.masking = None;
        }
    }

    /// Puts the cover up when the renderer `stopped` with a frame of before the capture on the layer that
    /// `may_show` a secret.
    fn cover_stopped_capture(&mut self, renderer: &RendererState, may_show: bool, stopped: bool) {
        let Some(after) = self.unmasked_until else {
            return;
        };
        if renderer.committed > after {
            self.unmasked_until = None;
        } else if stopped && may_show {
            self.masking.get_or_insert(Masking::after(after));
        }
    }

    /// Takes `event` in.
    pub(crate) fn on(
        &mut self,
        event: CoverEvent,
        always: bool,
        renderer: RendererState,
    ) -> CoverAnswer {
        match event {
            CoverEvent::Inactive => self.inactive = true,
            CoverEvent::Background => {
                self.inactive = true;
                self.away = true;
            }
            CoverEvent::Active => {
                self.inactive = false;
                self.secret = false;
                self.tried = false;
            }
            CoverEvent::Frame => {}
        }
        let may_show = self.may_show_secret(&renderer);
        // Kept until the scene is active: a frame that takes the secret away may not be on the screen yet
        // when the system takes its picture.
        self.secret |= self.inactive && may_show;
        let stopped = self.made && !renderer.alive && !renderer.away;
        self.cover_stopped_capture(&renderer, may_show, stopped);
        self.asked = stopped && !self.inactive && !self.tried;
        self.up = self.is_up(always);
        CoverAnswer {
            up: self.up,
            attach: self.asked,
            captured: self.captured,
        }
    }
}

#[cfg(test)]
mod tests;
