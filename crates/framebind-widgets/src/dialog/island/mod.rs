//! The island motion's state and geometry, on plain values: the card grows out of a pill at the
//! top centre of the safe area on a slightly bouncy spring, and its content fades in once the
//! shape covers it; a close reverses it.
//!
//! - **Progress.** One value `p`, 0 at the pill and 1 at the card, moved by the dialog's spring
//!   ([`ISLAND_SPRING`] unless the dialog sets another).
//!   Each edge of the shape is the pill's edge plus `p` of the way to the card's, so width,
//!   height and place change at their own rates. Past 1 each edge's overshoot is softened by
//!   `tanh` to at most [`MAX_OVERSHOOT_DP`].
//! - **The gap rule.** The content starts to fade in on the first step of an enter at which
//!   the shape's largest gap inside the card is at most [`CONTENT_GAP_DP`] less
//!   [`CORNER_INSET`] of the shape's radius: the content, laid out in the card's padding, is
//!   then inside the rounded shape. The start is latched for the enter.
//! - **Phases.** An enter ends when the content is at full opacity and the spring is within
//!   half a physical pixel of the card ([`crate::settle`]): the step that settles it puts `p` at
//!   1 exactly, and the next step ends the enter, so the shape is drawn once at the card. A close fades
//!   the content out with the shape held, then springs `p` to 0; the exit ends on the first
//!   step at which `p` is 0 or below, or at which the spring has settled at the pill.
//! - **Timing.** On the default spring (stiffness 60, damping ratio 0.7) an enter over a 440 dp
//!   travel at 3.25 px per dp first reaches `p` 1 after 425 ms at 120 Hz (433 ms at 60 Hz),
//!   peaks at about 1.046, and ends after 992 ms at 120 Hz. It ends at the spring's second
//!   crossing of the card because the spring moves there by about 0.46 px a frame, under the
//!   half pixel the rest rule allows; at 60 Hz a frame moves it twice as far, so the enter ends
//!   later (1,467 ms), and so would a longer travel at 120 Hz. The content's latch sets
//!   at `p` 0.961, after 383 ms at both rates, and the content is at full opacity 200 ms later.
//!   An exit is 150 ms of content fade and a shrink to the pill, 567 ms at 120 Hz (583 ms at
//!   60 Hz). The content's own times, 200 ms in and 150 ms out, and the shape's fade over the
//!   first 35% of the travel ([`SHAPE_FADE_PROGRESS`]) do not depend on the spring; a dialog
//!   may set another spring ([`Dialog::island_spring`](super::Dialog::island_spring)), which
//!   moves the first reach, the latch and the end.
//! - **The floor.** Once the content has latched in an enter, the shape is drawn at no less
//!   than the progress of the latch ([`Morph::shape_progress`]) for as long as the content
//!   shows, whatever the spring: a spring with a low damping ratio swings back under the card
//!   after its first overshoot, and the content would show outside the shape. The spring is
//!   not changed, and on the default spring (its lowest point after the overshoot is about
//!   0.998, above any latch) the floor changes nothing.
//! - **Turns.** A turn changes the spring's target and keeps its position and velocity; a
//!   content fade that turns starts its new curve at the level it has.
//!
//! The values are in dp in the dialog's own box. Nothing here reads a signal or a clock: the
//! dialog passes the frame time and the laid-out boxes to [`Morph::step`].

use std::f32::consts::FRAC_1_SQRT_2;

use framebind_core::{Edges, LayoutFrame, SpringConfig};

use super::CARD_PADDING_DP;
use crate::settle::spring_toward;
use crate::theme::RADIUS;
use crate::theme::SPACE;

/// The default island spring's stiffness (unit mass). It is the maintainer's tuning on the phone:
/// 600 looked too fast, 160 better but still fast, 100 good, and on 2026-12-05 the maintainer
/// chose 60 with the longer content fades below. With the damping ratio below, on a travel of
/// 440 dp the shape first reaches the card after 425 ms at 120 Hz and the enter ends after
/// 992 ms; an exit takes 567 ms.
const ISLAND_STIFFNESS: f32 = 60.0;
/// The default island spring's damping ratio: a step overshoots by about 4.6% of its travel.
const ISLAND_DAMPING_RATIO: f32 = 0.7;
/// The spring that moves the shape between the pill and the card unless the dialog sets another
/// ([`Dialog::island_spring`](super::Dialog::island_spring)).
pub(super) const ISLAND_SPRING: SpringConfig =
    SpringConfig::new(ISLAND_STIFFNESS, ISLAND_DAMPING_RATIO);
/// How long the content takes to fade in, in ms, whatever the spring.
const CONTENT_IN_MS: u32 = 200;
/// How long the content takes to fade out, in ms, whatever the spring.
const CONTENT_OUT_MS: u32 = 150;
/// How far inside the card's box the content is laid out, in dp: the card's padding.
const CONTENT_GAP_DP: f32 = CARD_PADDING_DP;
/// The part of a corner's radius by which a rounded corner cuts in along its diagonal: a point
/// `d` in from both edges of the corner is inside the quarter circle of radius `r` when
/// `d >= r * CORNER_INSET`.
const CORNER_INSET: f32 = 1.0 - FRAC_1_SQRT_2;
/// The pill's width, in dp, when the card is at least as wide.
const PILL_WIDTH_DP: f32 = 120.0;
/// The pill's height, in dp. Its radius is half of it.
const PILL_HEIGHT_DP: f32 = 36.0;
/// How far below the safe area's top the pill sits, in dp.
const PILL_GAP_DP: f32 = SPACE.s;
/// The most an edge goes past the card's, in dp (an overshoot reaches it only in `f32`
/// rounding): half the card's padding, so content laid out inside the padding stays inside the
/// shape, and the shape stays inside the dialog's margin.
const MAX_OVERSHOOT_DP: f32 = CARD_PADDING_DP / 2.0;
/// The progress by which the shape's fill and shadow reach their full alpha, whatever the
/// spring: over a tenth of the travel the pill appeared and vanished almost at once.
const SHAPE_FADE_PROGRESS: f32 = 0.35;

/// The shape drawn on one frame: its box and its corner radius, in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    pub(super) rect: LayoutFrame,
    pub(super) radius_dp: f32,
}

/// Where the shape starts and ends on one frame: the pill and the card's laid-out box, and the
/// screen's density for the half-pixel rule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Geometry {
    pill: LayoutFrame,
    card: LayoutFrame,
    px_per_dp: f32,
    /// The corner radius the shape ends at, in dp.
    card_radius_dp: f32,
}

impl Geometry {
    /// The geometry in a dialog box `box_width_dp` wide with `safe_area` and the card's box
    /// `card`. The pill is centred on the safe area's horizontal centre, [`PILL_GAP_DP`] below
    /// its top, and never wider than the card.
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

    /// This geometry with the shape ending at corners of `radius_dp`, the look's overlay radius.
    /// A geometry starts with the default look's, `RADIUS.l`.
    pub(super) fn with_card_radius(mut self, radius_dp: f32) -> Geometry {
        self.card_radius_dp = radius_dp;
        self
    }

    /// Whether every value is finite and the density is above 0. A geometry that is not valid
    /// moves nothing: a density that is not finite makes the travel in px not finite, so the
    /// spring never settles, and a density of 0 makes it 0, so the spring settles at once.
    fn is_valid(&self) -> bool {
        let rect_finite = |r: LayoutFrame| [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite());
        let density_valid = self.px_per_dp.is_finite() && self.px_per_dp > 0.0;
        rect_finite(self.pill) && rect_finite(self.card) && density_valid
    }

    /// The largest distance an edge travels from the pill to the card, in physical px.
    fn travel_px(&self) -> f32 {
        let [pill, card] = [self.pill, self.card].map(edges);
        let travel = (0..4).fold(0.0_f32, |most, i| most.max((card[i] - pill[i]).abs()));
        travel * self.px_per_dp
    }

    /// The shape at progress `p`. Below 0 it is the pill.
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

    /// Whether the shape at progress `p` covers the card's content, by the gap rule.
    fn covers_content(&self, p: f32) -> bool {
        let shape = self.shape(p);
        content_fits(gap_dp(shape.rect, self.card), shape.radius_dp)
    }
}

/// A box's left, top, right and bottom edges.
fn edges(r: LayoutFrame) -> [f32; 4] {
    [r.x, r.y, r.x + r.w, r.y + r.h]
}

/// One edge at progress `p`: on the line from the pill's edge to the card's up to 1, and past
/// 1 the card's edge plus the overshoot softened by `tanh`, so it is at most
/// [`MAX_OVERSHOOT_DP`] and has no flat top.
fn edge_at(p: f32, pill: f32, card: f32) -> f32 {
    if p <= 1.0 {
        return pill + p.max(0.0) * (card - pill);
    }
    let raw = (p - 1.0) * (card - pill);
    card + MAX_OVERSHOOT_DP * (raw / MAX_OVERSHOOT_DP).tanh()
}

/// The largest distance by which an edge of `shape` lies inside `card`, in dp: 0 once the
/// shape covers the card's box.
fn gap_dp(shape: LayoutFrame, card: LayoutFrame) -> f32 {
    let [s, c] = [shape, card].map(edges);
    let inside = [s[0] - c[0], s[1] - c[1], c[2] - s[2], c[3] - s[3]];
    inside.iter().fold(0.0_f32, |most, &d| most.max(d))
}

/// Whether content laid out [`CONTENT_GAP_DP`] inside the card is inside a shape that lies at
/// most `gap_dp` inside it with corners of `radius_dp`.
fn content_fits(gap_dp: f32, radius_dp: f32) -> bool {
    gap_dp <= CONTENT_GAP_DP - CORNER_INSET * radius_dp
}

/// The alpha the shape's fill and shadow are drawn at, as a part of their colour's alpha.
pub(super) fn shape_alpha(p: f32) -> f32 {
    (p / SHAPE_FADE_PROGRESS).clamp(0.0, 1.0)
}

/// The alpha the scrim is drawn at, as a part of the scrim colour's alpha.
pub(super) fn scrim_alpha(p: f32) -> f32 {
    p.clamp(0.0, 1.0)
}

/// The content's fade in: a decelerating quint from 0 at `t = 0` to 1 at `t = 1`.
fn fade_in_level(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(5)
}

/// The place on [`fade_in_level`], from 0 to 1, at which the content has `level`.
fn fade_in_fraction(level: f32) -> f32 {
    1.0 - (1.0 - level.clamp(0.0, 1.0)).powf(0.2)
}

/// The content's fade out: an accelerating quint from 1 at `t = 0` to 0 at `t = 1`.
fn fade_out_level(t: f32) -> f32 {
    1.0 - t.clamp(0.0, 1.0).powi(5)
}

/// The place on [`fade_out_level`], from 0 to 1, at which the content has `level`.
fn fade_out_fraction(level: f32) -> f32 {
    (1.0 - level.clamp(0.0, 1.0)).powf(0.2)
}

/// Where the island is between closed and open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Closed,
    Entering,
    /// Open and at rest: the dialog draws its own scrim and card.
    Settled,
    Leaving,
}

/// Where the content's fade is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Content {
    Hidden,
    FadingIn,
    Shown,
    FadingOut,
}

/// The island's state: the spring's progress and velocity, the phase, and the content's fade.
/// A plain value, stepped in place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Morph {
    spring: SpringConfig,
    progress: f32,
    /// The progress at which this enter's content latched, while the content shows or fades; 0
    /// otherwise. The shape is drawn at no less than it ([`Morph::shape_progress`]).
    latched_progress: f32,
    /// In progress per second.
    velocity: f32,
    phase: Phase,
    content: Content,
    content_level: f32,
    /// How far along the current content curve, 0..=1.
    content_fraction: f32,
}

impl Morph {
    /// A closed island on [`ISLAND_SPRING`].
    #[cfg(test)]
    pub(super) fn new() -> Morph {
        Morph::with_spring(ISLAND_SPRING)
    }

    /// A closed island on `spring`.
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

    /// The spring's progress: 0 at the pill, 1 at the card, past 1 in the overshoot. The shape is
    /// drawn at [`Morph::shape_progress`].
    #[cfg(test)]
    pub(super) fn progress(&self) -> f32 {
        self.progress
    }

    /// The progress the shape is drawn at: [`Morph::progress`], but never below the progress at
    /// which the content latched while the content shows or fades. A spring with a low damping
    /// ratio swings back under the card after the latch, and the content, laid out in the card's
    /// padding, would then show outside the shape; the spring itself is not changed. The same
    /// as `progress` before the latch, once the content is hidden again, and for any spring
    /// whose lowest point after its first overshoot is above the latch, as the default's is.
    pub(super) fn shape_progress(&self) -> f32 {
        if self.content == Content::Hidden {
            self.progress
        } else {
            self.progress.max(self.latched_progress)
        }
    }

    /// The content's opacity, 0..=1.
    pub(super) fn content_level(&self) -> f32 {
        self.content_level
    }

    /// Whether the dialog's actions are enabled: while the content shows or fades. False in an
    /// enter until the gap rule holds, and again once a close has faded the content out, so a
    /// button never draws disabled while it shows. During an exit the shield, not this value,
    /// keeps the actions from being pressed.
    pub(super) fn actions_enabled(&self) -> bool {
        self.content != Content::Hidden
    }

    /// Whether the content's fade in or out runs, so its level changes on each step.
    pub(super) fn is_fading(&self) -> bool {
        matches!(self.content, Content::FadingIn | Content::FadingOut)
    }

    /// Whether the island is open and at rest.
    pub(super) fn is_settled(&self) -> bool {
        self.phase == Phase::Settled
    }

    /// Whether a close is running.
    pub(super) fn is_leaving(&self) -> bool {
        self.phase == Phase::Leaving
    }

    /// Whether the island is on screen: opening, open, or on its way out.
    pub(super) fn is_on_screen(&self) -> bool {
        self.phase != Phase::Closed
    }

    /// Whether an enter or an exit is running, so the island wants steps.
    pub(super) fn is_moving(&self) -> bool {
        matches!(self.phase, Phase::Entering | Phase::Leaving)
    }

    /// Starts opening from where the shape is, with the velocity it has. A content fading out
    /// fades back in from its level. With `reduce_motion` the island is open and at rest at once.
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

    /// Starts closing: a content that shows or fades in fades out from its level while the
    /// shape holds, then the shape shrinks. With `reduce_motion` the island is closed at once.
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

    /// Ends an exit at once (another dialog opened); returns whether there was one. It does
    /// nothing to an island that is closed, opening or open.
    pub(super) fn end_exit(&mut self) -> bool {
        if self.phase != Phase::Leaving {
            return false;
        }
        self.end();
        true
    }

    /// Brings a running motion to its end at once, as `reduce_motion` does: an enter is open
    /// and at rest, an exit closed. It does nothing to an island that is closed or at rest.
    pub(super) fn skip_to_end(&mut self) {
        match self.phase {
            Phase::Entering => self.open(true),
            Phase::Leaving => self.end(),
            Phase::Closed | Phase::Settled => {}
        }
    }

    /// Steps the motion `dt_ms` on in `geometry`; returns whether it still runs. A `dt_ms` that
    /// is not above 0 and finite, or a geometry that is not valid, changes nothing.
    pub(super) fn step(&mut self, dt_ms: f32, geometry: &Geometry) -> bool {
        if !geometry.is_valid() {
            return self.is_moving();
        }
        self.advance(dt_ms, Some(geometry))
    }

    /// Steps the motion `dt_ms` on while the dialog's box is not laid out: the spring and the
    /// content's fade move, but with no box to judge them by the latch is not set and the
    /// spring is not taken as settled. An exit still ends at `p <= 0`.
    pub(super) fn step_before_layout(&mut self, dt_ms: f32) -> bool {
        self.advance(dt_ms, None)
    }

    /// One step of [`Morph::step`] or [`Morph::step_before_layout`]; `geometry` is `None` before
    /// the layout.
    fn advance(&mut self, dt_ms: f32, geometry: Option<&Geometry>) -> bool {
        if !self.is_moving() || !(dt_ms > 0.0 && dt_ms.is_finite()) {
            return self.is_moving();
        }
        // The enter hands over only from a step that starts at rest at the card, so the step
        // that settles the spring (and puts `p` at 1) is still drawn as the shape.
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

    /// Where the spring is heading: the card while the island opens or its content shows, the
    /// pill once a close has faded the content out.
    fn target(&self) -> f32 {
        if self.phase == Phase::Leaving && self.content == Content::Hidden {
            0.0
        } else {
            1.0
        }
    }

    /// Moves the spring `dt_ms` on; returns whether it has settled at its target by
    /// [`spring_toward`]'s half-pixel rule over `travel_px`, the physical px of one unit of
    /// progress, which also puts it at its target exactly. With no travel (before the layout) the
    /// spring moves and is never taken as settled.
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
        // Rest is judged over the step itself, with no `RestFrame`: the ticker starts only from
        // rest (closed, or settled at the card with the content still to fade out), so a short
        // first step after a start never meets a moving spring near its end.
        let (progress, velocity) = (&mut self.progress, &mut self.velocity);
        let step = (dt_ms, dt_ms);
        !spring_toward(self.spring, progress, velocity, target, step, travel_px)
    }

    /// Moves a running content fade `dt_ms` on along its curve.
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

    /// Drops the shape's floor once a close has faded the content out. A spring that swung
    /// under the floor starts its shrink from the floor, at rest, so the shape drawn does not
    /// jump to where the spring is.
    fn release_floor(&mut self) {
        if self.progress < self.latched_progress {
            self.progress = self.latched_progress;
            self.velocity = 0.0;
        }
        self.latched_progress = 0.0;
    }

    /// Closes the island at once: the pill's place, no velocity, no content.
    fn end(&mut self) {
        *self = Morph::with_spring(self.spring);
    }
}

#[cfg(test)]
mod tests;
