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
//!   ([`LINGERS`]), or shows one in the masked frame; or that frame was not completed. The masked frame alone is no help: an iPhone takes its picture before that frame is on the
//!   screen.
//! - **A renderer that stopped** (the system refused its work, Metal did not start) is replaced by one
//!   attach for each time the scene is active.

use std::time::Duration;

use crate::codes::{
    COVER_ATTACH, COVER_EVENT_ACTIVE, COVER_EVENT_BACKGROUND, COVER_EVENT_FRAME,
    COVER_EVENT_INACTIVE, COVER_UP,
};

/// How long after the frame that took a secret off the page the glass may still show it: a committed frame
/// waits for its turn on the display, and the main thread may tell of the scene's moves late. A cover too
/// many is the right side.
pub(crate) const LINGERS: Duration = Duration::from_secs(1);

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
    /// The number of the newest frame it committed.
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
}

impl CoverAnswer {
    /// The `COVER_*` bits of `framebind_host_cover`'s answer.
    pub(crate) fn bits(self) -> i32 {
        let up = if self.up { COVER_UP } else { 0 };
        let attach = if self.attach { COVER_ATTACH } else { 0 };
        up | attach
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
    }

    /// The shell attaches a layer, whether or not a renderer starts.
    pub(crate) fn attaching(&mut self) {
        self.made = true;
        self.tried |= std::mem::take(&mut self.asked);
    }

    /// Whether the cover is up; `always` is false for an app that opted out.
    pub(crate) fn is_up(&self, always: bool) -> bool {
        self.unmasked || (always && self.inactive) || (self.away && self.secret)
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
        self.asked = stopped && !self.inactive && !self.tried;
        CoverAnswer {
            up: self.is_up(always),
            attach: self.asked,
        }
    }
}

#[cfg(test)]
mod tests;
