//! The state and geometry of the island motion, as plain values in dp. The card grows out of a pill
//! at the top of the safe area, and its content fades in once the shape covers it.
//!
//! A spring moves the progress from 0 (pill) to 1 (card). An enter fades the content in as soon as
//! [`Geometry::covers_content`] holds and ends when both are done. A close fades the content out
//! while the shape holds, and then springs back to 0. A motion that turns round keeps the spring's
//! position and velocity.
//!
//! While the content shows, the shape is never drawn smaller than it was when the content began to
//! show. A spring with a low damping ratio swings back below that, and the content would stick out.

use std::f32::consts::FRAC_1_SQRT_2;

use framebind_core::{Edges, LayoutFrame, SpringConfig};

use super::CARD_PADDING_DP;
use crate::settle::spring_toward;
use crate::theme::RADIUS;
use crate::theme::SPACE;

/// Unit mass. Tuned by eye on a phone.
const ISLAND_STIFFNESS: f32 = 60.0;
/// Overshoots by about 4.6 % of the travel.
const ISLAND_DAMPING_RATIO: f32 = 0.7;
pub(super) const ISLAND_SPRING: SpringConfig =
    SpringConfig::new(ISLAND_STIFFNESS, ISLAND_DAMPING_RATIO);
/// In ms, for every spring.
const CONTENT_IN_MS: u32 = 200;
/// In ms, for every spring.
const CONTENT_OUT_MS: u32 = 150;
/// How far inside the card's box the content is laid out.
const CONTENT_GAP_DP: f32 = CARD_PADDING_DP;
/// A point `d` in from both edges of a corner with radius `r` is inside the arc when `d >= r *
/// CORNER_INSET`.
const CORNER_INSET: f32 = 1.0 - FRAC_1_SQRT_2;
/// Less when the card is narrower.
const PILL_WIDTH_DP: f32 = 120.0;
const PILL_HEIGHT_DP: f32 = 36.0;
/// Below the safe area's top.
const PILL_GAP_DP: f32 = SPACE.s;
/// The most an edge goes past the card's: half the card's padding, which keeps the content inside
/// the shape and the shape inside the dialog's margin.
const MAX_OVERSHOOT_DP: f32 = CARD_PADDING_DP / 2.0;
/// The progress at which the shape is opaque. With a smaller value the pill appears almost at once.
const SHAPE_FADE_PROGRESS: f32 = 0.35;

/// The shape of one frame, in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    pub(super) rect: LayoutFrame,
    pub(super) radius_dp: f32,
}

/// Where the shape starts and ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Geometry {
    pill: LayoutFrame,
    card: LayoutFrame,
    px_per_dp: f32,
    card_radius_dp: f32,
}

impl Geometry {
    /// The geometry for a dialog box `box_width_dp` wide. The pill is centred in the safe area and
    /// never wider than the card.
    pub(super) fn new(
        box_width_dp: f32,
        safe_area: Edges,
        card: LayoutFrame,
        px_per_dp: f32,
    ) -> Geometry {
        let width = PILL_WIDTH_DP.min(card.w);
        let centre = (safe_area.start + box_width_dp - safe_area.end) / 2.0;
        let pill = LayoutFrame {
            x: centre - width / 2.0,
            y: safe_area.top + PILL_GAP_DP,
            w: width,
            h: PILL_HEIGHT_DP,
        };
        Geometry {
            pill,
            card,
            px_per_dp,
            card_radius_dp: RADIUS.l,
        }
    }

    /// Sets the look's overlay radius in place of `RADIUS.l`.
    pub(super) fn with_card_radius(mut self, radius_dp: f32) -> Geometry {
        self.card_radius_dp = radius_dp;
        self
    }

    /// With a bad density the spring would never settle, or settle at once.
    fn is_valid(&self) -> bool {
        let rect_finite = |r: LayoutFrame| [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite());
        let density_valid = self.px_per_dp.is_finite() && self.px_per_dp > 0.0;
        rect_finite(self.pill) && rect_finite(self.card) && density_valid
    }

    /// The largest distance an edge travels, in physical pixels.
    fn travel_px(&self) -> f32 {
        let [pill, card] = [self.pill, self.card].map(edges);
        let travel = (0..4).fold(0.0_f32, |most, i| most.max((card[i] - pill[i]).abs()));
        travel * self.px_per_dp
    }

    pub(super) fn shape(&self, p: f32) -> Shape {
        let [pill, card] = [self.pill, self.card].map(edges);
        let [left, top, right, bottom] = [0, 1, 2, 3].map(|i| edge_at(p, pill[i], card[i]));
        let rect = LayoutFrame {
            x: left,
            y: top,
            w: (right - left).max(0.0),
            h: (bottom - top).max(0.0),
        };
        let pill_radius = PILL_HEIGHT_DP / 2.0;
        let radius = pill_radius + p.clamp(0.0, 1.0) * (self.card_radius_dp - pill_radius);
        let radius_dp = radius.min(rect.w.min(rect.h) / 2.0).max(0.0);
        Shape { rect, radius_dp }
    }

    /// Whether the shape at progress `p` covers the card's content.
    fn covers_content(&self, p: f32) -> bool {
        let shape = self.shape(p);
        content_fits(gap_dp(shape.rect, self.card), shape.radius_dp)
    }
}

/// Left, top, right and bottom.
fn edges(r: LayoutFrame) -> [f32; 4] {
    [r.x, r.y, r.x + r.w, r.y + r.h]
}

/// One edge at progress `p`. The overshoot past 1 is softened by `tanh` to at most
/// [`MAX_OVERSHOOT_DP`], without a flat top.
fn edge_at(p: f32, pill: f32, card: f32) -> f32 {
    if p <= 1.0 {
        return pill + p.max(0.0) * (card - pill);
    }
    let raw = (p - 1.0) * (card - pill);
    card + MAX_OVERSHOOT_DP * (raw / MAX_OVERSHOOT_DP).tanh()
}

/// The largest distance by which an edge of `shape` lies inside `card`, in dp.
fn gap_dp(shape: LayoutFrame, card: LayoutFrame) -> f32 {
    let [s, c] = [shape, card].map(edges);
    let inside = [s[0] - c[0], s[1] - c[1], c[2] - s[2], c[3] - s[3]];
    inside.iter().fold(0.0_f32, |most, &d| most.max(d))
}

/// Whether content [`CONTENT_GAP_DP`] inside the card lies in a shape that is `gap_dp` smaller than
/// the card and has corners of `radius_dp`.
fn content_fits(gap_dp: f32, radius_dp: f32) -> bool {
    gap_dp <= CONTENT_GAP_DP - CORNER_INSET * radius_dp
}

/// A factor for the alpha of the shape's fill and shadow.
pub(super) fn shape_alpha(p: f32) -> f32 {
    (p / SHAPE_FADE_PROGRESS).clamp(0.0, 1.0)
}

/// A factor for the scrim's alpha.
pub(super) fn scrim_alpha(p: f32) -> f32 {
    p.clamp(0.0, 1.0)
}

/// A decelerating quintic from 0 to 1.
fn fade_in_level(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(5)
}

/// The inverse of [`fade_in_level`].
fn fade_in_fraction(level: f32) -> f32 {
    1.0 - (1.0 - level.clamp(0.0, 1.0)).powf(0.2)
}

/// An accelerating quintic from 1 to 0.
fn fade_out_level(t: f32) -> f32 {
    1.0 - t.clamp(0.0, 1.0).powi(5)
}

/// The inverse of [`fade_out_level`].
fn fade_out_fraction(level: f32) -> f32 {
    (1.0 - level.clamp(0.0, 1.0)).powf(0.2)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Closed,
    Entering,
    /// Open and at rest: the dialog draws its own scrim and card.
    Settled,
    Leaving,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Content {
    Hidden,
    FadingIn,
    Shown,
    FadingOut,
}

/// The island's state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Morph {
    spring: SpringConfig,
    progress: f32,
    /// The progress at which the content began to show, or 0 while it is hidden.
    latched_progress: f32,
    /// In progress per second.
    velocity: f32,
    phase: Phase,
    content: Content,
    content_level: f32,
    /// How far along the content's curve, 0 to 1.
    content_fraction: f32,
}

impl Morph {
    #[cfg(test)]
    pub(super) fn new() -> Morph {
        Morph::with_spring(ISLAND_SPRING)
    }

    pub(super) fn with_spring(spring: SpringConfig) -> Morph {
        Morph {
            spring,
            progress: 0.0,
            latched_progress: 0.0,
            velocity: 0.0,
            phase: Phase::Closed,
            content: Content::Hidden,
            content_level: 0.0,
            content_fraction: 0.0,
        }
    }

    /// The spring's progress. The shape is drawn at [`Morph::shape_progress`].
    #[cfg(test)]
    pub(super) fn progress(&self) -> f32 {
        self.progress
    }

    /// The progress to draw the shape at: never below the one at which the content began to show,
    /// while it shows.
    pub(super) fn shape_progress(&self) -> f32 {
        if self.content == Content::Hidden {
            self.progress
        } else {
            self.progress.max(self.latched_progress)
        }
    }

    pub(super) fn content_level(&self) -> f32 {
        self.content_level
    }

    /// Whether the dialog's buttons are enabled: while the content shows or fades, so a button is
    /// never drawn disabled. During an exit the shield blocks them.
    pub(super) fn actions_enabled(&self) -> bool {
        self.content != Content::Hidden
    }

    /// Whether the content's level changes on each step.
    pub(super) fn is_fading(&self) -> bool {
        matches!(self.content, Content::FadingIn | Content::FadingOut)
    }

    pub(super) fn is_settled(&self) -> bool {
        self.phase == Phase::Settled
    }

    pub(super) fn is_leaving(&self) -> bool {
        self.phase == Phase::Leaving
    }

    pub(super) fn is_on_screen(&self) -> bool {
        self.phase != Phase::Closed
    }

    pub(super) fn is_moving(&self) -> bool {
        matches!(self.phase, Phase::Entering | Phase::Leaving)
    }

    /// Starts opening from where the shape is, with the velocity it has.
    pub(super) fn open(&mut self, reduce_motion: bool) {
        if reduce_motion {
            *self = Morph {
                progress: 1.0,
                latched_progress: 0.0,
                velocity: 0.0,
                phase: Phase::Settled,
                content: Content::Shown,
                content_level: 1.0,
                content_fraction: 1.0,
                ..*self
            };
            return;
        }
        if !matches!(self.phase, Phase::Closed | Phase::Leaving) {
            return;
        }
        self.phase = Phase::Entering;
        if self.content == Content::FadingOut {
            self.content = Content::FadingIn;
            self.content_fraction = fade_in_fraction(self.content_level);
        }
    }

    /// Starts closing: the content fades out first, then the shape shrinks.
    pub(super) fn close(&mut self, reduce_motion: bool) {
        if self.phase == Phase::Closed {
            return;
        }
        if reduce_motion {
            self.end();
            return;
        }
        if self.phase == Phase::Leaving {
            return;
        }
        self.phase = Phase::Leaving;
        if matches!(self.content, Content::FadingIn | Content::Shown) {
            self.content = Content::FadingOut;
            self.content_fraction = fade_out_fraction(self.content_level);
        }
    }

    /// Ends a running exit at once. Returns whether there was one.
    pub(super) fn end_exit(&mut self) -> bool {
        if self.phase != Phase::Leaving {
            return false;
        }
        self.end();
        true
    }

    /// Ends a running motion at once, as `reduce_motion` does.
    pub(super) fn skip_to_end(&mut self) {
        match self.phase {
            Phase::Entering => self.open(true),
            Phase::Leaving => self.end(),
            Phase::Closed | Phase::Settled => {}
        }
    }

    /// Steps the motion and returns whether it still runs. A `dt_ms` that is not finite and
    /// positive, or a geometry that is not valid, changes nothing.
    pub(super) fn step(&mut self, dt_ms: f32, geometry: &Geometry) -> bool {
        if !geometry.is_valid() {
            return self.is_moving();
        }
        self.advance(dt_ms, Some(geometry))
    }

    /// A step while the dialog's box is not laid out. The spring moves, but nothing can say whether
    /// it has settled or whether the shape covers the content.
    pub(super) fn step_before_layout(&mut self, dt_ms: f32) -> bool {
        self.advance(dt_ms, None)
    }

    fn advance(&mut self, dt_ms: f32, geometry: Option<&Geometry>) -> bool {
        if !self.is_moving() || !(dt_ms > 0.0 && dt_ms.is_finite()) {
            return self.is_moving();
        }
        // The step that settles the spring is still drawn as the shape, so the enter ends one step
        // later.
        let at_card = self.progress == 1.0 && self.velocity == 0.0;
        self.step_content(dt_ms);
        let settled = self.step_spring(dt_ms, geometry.map(Geometry::travel_px));
        if let Some(geometry) = geometry
            && self.phase == Phase::Entering
            && self.content == Content::Hidden
            && geometry.covers_content(self.progress)
        {
            self.content = Content::FadingIn;
            self.content_fraction = 0.0;
            self.latched_progress = self.progress;
        }
        match self.phase {
            Phase::Entering if settled && at_card && self.content == Content::Shown => {
                self.phase = Phase::Settled;
            }
            Phase::Leaving
                if self.content == Content::Hidden && (settled || self.progress <= 0.0) =>
            {
                self.end();
            }
            _ => {}
        }
        self.is_moving()
    }

    fn target(&self) -> f32 {
        if self.phase == Phase::Leaving && self.content == Content::Hidden {
            0.0
        } else {
            1.0
        }
    }

    /// Moves the spring and returns whether it has settled, by the half-pixel rule of
    /// [`spring_toward`]. Without `travel_px` it never settles.
    fn step_spring(&mut self, dt_ms: f32, travel_px: Option<f32>) -> bool {
        let target = self.target();
        let Some(travel_px) = travel_px else {
            let (displacement, velocity) =
                self.spring
                    .step(self.progress - target, self.velocity, dt_ms);
            self.progress = target + displacement;
            self.velocity = velocity;
            return false;
        };
        // The ticker starts only from rest, so no short first step meets a spring that moves near
        // its end. That is why the step can stand in for a whole frame here.
        let (progress, velocity) = (&mut self.progress, &mut self.velocity);
        let step = (dt_ms, dt_ms);
        !spring_toward(self.spring, progress, velocity, target, step, travel_px)
    }

    fn step_content(&mut self, dt_ms: f32) {
        let (length_ms, fading_in) = match self.content {
            Content::FadingIn => (CONTENT_IN_MS, true),
            Content::FadingOut => (CONTENT_OUT_MS, false),
            Content::Hidden | Content::Shown => return,
        };
        let t = self.content_fraction + dt_ms / length_ms as f32;
        if t < 1.0 {
            self.content_fraction = t;
            self.content_level = if fading_in {
                fade_in_level(t)
            } else {
                fade_out_level(t)
            };
            return;
        }
        (self.content, self.content_level, self.content_fraction) = if fading_in {
            (Content::Shown, 1.0, 1.0)
        } else {
            self.release_floor();
            (Content::Hidden, 0.0, 0.0)
        };
    }

    /// A spring that swung below the floor starts its shrink from the floor, at rest. The shape
    /// would jump otherwise.
    fn release_floor(&mut self) {
        if self.progress < self.latched_progress {
            self.progress = self.latched_progress;
            self.velocity = 0.0;
        }
        self.latched_progress = 0.0;
    }

    fn end(&mut self) {
        *self = Morph::with_spring(self.spring);
    }
}

#[cfg(test)]
mod tests;
