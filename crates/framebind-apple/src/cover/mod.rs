//! When the shell's privacy cover is up, and when a stopped renderer is replaced. The cover is an
//! opaque window over the app (`PrivacyCover.swift`). The shell asks at each move of the scene and
//! after each frame.
//!
//! - The cover is up while the scene is not active. A return from the background gets a fresh
//!   layer, so no picture from before is under it.
//! - An app that opts out has the cover only in the background, and only when the system's picture
//!   could show a secret: the page showed one while it left or shortly before ([`LINGERS`]), or the
//!   masked frame did not complete. The masked frame alone does not help, since an iPhone takes its
//!   picture before that frame is on the screen.
//! - An app that hides all of itself in a capture (`CaptureHiding::App`) has the cover as long as
//!   the screen is recorded or mirrored.
//! - A capture that starts while the cover is up keeps it up until the page is on the display with
//!   its secrets hidden, at most [`MAX_MASKING_NS`] while the renderer draws. An app that changes
//!   its choice during a capture gets the same: one that hides something from now on, and one that
//!   hides its secrets in place of the whole app.
//! - When the renderer stops before it drew without the secrets of a capture, the layer keeps the
//!   old frame. The cover goes up and stays until a new renderer draws or the capture ends.
//! - A stopped renderer is replaced once for each time the scene is active.

use std::time::Duration;

use framebind_host::CaptureHiding;

use crate::codes::{
    COVER_ATTACH, COVER_CAPTURED, COVER_EVENT_ACTIVE, COVER_EVENT_BACKGROUND, COVER_EVENT_FRAME,
    COVER_EVENT_INACTIVE, COVER_UP,
};

/// How long the display may still show a secret after the frame that took it off the page. A
/// committed frame waits for its turn, and the main thread may hear of the scene's moves late.
pub(crate) const LINGERS: Duration = Duration::from_secs(1);

/// Longest wait for the masked frames of a capture while the renderer draws, counted from the first
/// frame asked for. A layer without a free drawable holds a frame up as long.
pub(crate) const MAX_MASKING_NS: i64 = 1_000_000_000;

/// The wait for the masked frames of a capture.
#[derive(Clone, Copy, Debug)]
struct Masking {
    /// The last frame handed over before the capture. Every later one is masked.
    after: u64,
    /// The first masked frame that was seen committed.
    committed: Option<u64>,
    /// When the first frame was asked for, while the renderer draws.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoverEvent {
    /// A system dialog, Control Centre or the app switcher is in front.
    Inactive,
    /// The layer is about to go.
    Background,
    Active,
    /// A frame was asked for, whether or not it drew.
    Frame,
}

impl CoverEvent {
    /// The event of a `COVER_EVENT_*` code.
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

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RendererState {
    /// A layer is attached and its renderer draws.
    pub(crate) alive: bool,
    /// In the background, where no layer is attached.
    pub(crate) away: bool,
    /// The last frame painted a secret.
    pub(crate) secret: bool,
    /// The time of the event, on a monotonic clock.
    pub(crate) at: Duration,
    /// The last frame handed to the renderer.
    pub(crate) submitted: u64,
    /// The newest frame it committed, also when it has stopped since.
    pub(crate) committed: u64,
}

#[derive(Clone, Copy, Debug)]
struct Hidden {
    /// The time of the event right after that frame.
    at: Duration,
    /// Its number, or a later one.
    frame: u64,
}

impl Hidden {
    /// Whether the display may still show the frame before it. A stopped renderer may never have
    /// drawn it.
    fn lingers(self, renderer: &RendererState) -> bool {
        renderer.at.saturating_sub(self.at) < LINGERS
            || !renderer.alive
            || renderer.committed < self.frame
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CoverAnswer {
    pub(crate) up: bool,
    /// The shell attaches the layer again.
    pub(crate) attach: bool,
    pub(crate) captured: bool,
}

impl CoverAnswer {
    pub(crate) fn bits(self) -> i32 {
        let up = if self.up { COVER_UP } else { 0 };
        let attach = if self.attach { COVER_ATTACH } else { 0 };
        let captured = if self.captured { COVER_CAPTURED } else { 0 };
        up | attach | captured
    }
}

/// The cover of one scene, which starts active.
#[derive(Debug, Default)]
pub(crate) struct PrivacyCover {
    inactive: bool,
    away: bool,
    /// The page showed a secret since the scene stopped being active.
    secret: bool,
    shown: bool,
    /// The frame that took the last secret away. `None` on a fresh layer.
    hidden: Option<Hidden>,
    captured: bool,
    up: bool,
    /// The screen is captured, whatever the app hides.
    heard: bool,
    /// The screen is captured and the frames hide something.
    masks: bool,
    /// The last frame before a capture that hides something, until a later one is committed or the
    /// layer is a fresh one.
    unmasked_until: Option<u64>,
    masking: Option<Masking>,
    /// The layer may show a frame that is not masked.
    unmasked: bool,
    /// An attach was made since the app was shown. Before the shell has a layout there is none, and
    /// its first layout attaches.
    made: bool,
    /// The last answer asked for an attach, and none came yet.
    asked: bool,
    /// The attach asked for since the scene became active was made.
    tried: bool,
}

impl PrivacyCover {
    /// The layer is about to go for the background. The cover is up until [`Self::masked`], which
    /// takes this answer, also after a panic on the way.
    pub(crate) fn leaving(&mut self) -> bool {
        self.made = false;
        self.away = true;
        std::mem::replace(&mut self.unmasked, true)
    }

    /// The masked frame completed. A layer that held an unmasked frame `before` may still hold it.
    pub(crate) fn masked(&mut self, before: bool) {
        self.unmasked = before;
    }

    /// The last frame before the layer goes was painted. The system's picture may be of it or of
    /// the one before.
    pub(crate) fn drew(&mut self, secret: bool) {
        self.secret |= secret;
    }

    /// The app is shown again, on a fresh layer.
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

    /// `always` is false for an app that opted out.
    pub(crate) fn is_up(&self, always: bool) -> bool {
        self.unmasked
            || self.captured
            || self.masking.is_some()
            || (always && self.inactive)
            || (self.away && self.secret)
    }

    /// Whether the page shows a secret, or lost one so shortly ago that the display may still show
    /// it.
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

    pub(crate) fn hears_a_capture(&self) -> bool {
        self.heard
    }

    /// The screen is captured or not, and the app hides `hiding` then, which it may change at any
    /// time. `unmasked` is the last frame handed to the renderer with its secrets in it.
    pub(crate) fn capture(&mut self, captured: bool, hiding: CaptureHiding, unmasked: u64) {
        let hid = self.masks;
        let covered = self.captured && self.up;
        self.heard = captured;
        self.captured = captured && hiding == CaptureHiding::App;
        self.masks = captured && hiding != CaptureHiding::Nothing;
        if !self.masks {
            self.unmasked_until = None;
            self.masking = None;
        } else if self.away {
            // The layer goes, and the return brings a fresh one with masked frames only.
        } else if !hid {
            self.unmasked_until = Some(unmasked);
            self.masking = self.up.then(|| Masking::after(unmasked));
        } else if covered && !self.captured {
            // From the whole app to its secrets: the page comes out from under the cover.
            let after = self.unmasked_until.unwrap_or(0);
            self.masking.get_or_insert(Masking::after(after));
        }
    }

    /// While this is true, a frame that is asked for has to be drawn even when nothing changed.
    pub(crate) fn is_masking(&self) -> bool {
        self.masking.is_some()
    }

    /// The latest end of the wait on the frame clock. The host asks for a frame then, since a panic
    /// of the app's code may have ended the ones before.
    pub(crate) fn masking_ends_ns(&self) -> Option<i64> {
        let since = self.masking?.since?;
        Some(since.saturating_add(MAX_MASKING_NS))
    }

    /// A frame was asked for at `now_ns`. `presented` is the newest frame the renderer committed,
    /// or `u64::MAX` when it does not draw.
    ///
    /// The second masked frame that is committed ends the wait. The layer has two drawables
    /// (`MAX_DRAWABLES`) and gives one back only once the other is on the display. So the second
    /// masked frame got the drawable of the last frame with a secret, and the first masked one
    /// shows.
    pub(crate) fn frame_asked(&mut self, now_ns: i64, presented: u64) {
        let Some(masking) = &mut self.masking else {
            return;
        };
        if self.made && presented == u64::MAX {
            // Stopped: the layer keeps what it holds until another renderer draws.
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

    /// Puts the cover up when the renderer `stopped` and left a frame from before the capture on
    /// the layer that `may_show` a secret.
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
        // Kept until the scene is active: the system may take its picture before the frame without
        // the secret is on the screen.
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
