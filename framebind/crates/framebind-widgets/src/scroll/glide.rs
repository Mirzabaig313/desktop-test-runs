//! Following a fling the host runs with its platform's scroller (D-ANIM-06, spec §3.4): the
//! content goes where the host's reports say, moves on at the last speed through a frame with
//! no report, and hands its speed to the bounce at an edge.
//!
//! The reports come from the platform's clock, not only from frame and event times: a late
//! frame shows where the platform's scroller is by then, as a platform list does.

use framebind_core::{FlingSample, FlingState};

use super::physics::{Motion, Scroll, StartHost};

/// A fling the host runs, as the content follows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Glide {
    /// The offset at the start.
    from: f32,
    /// The direction along the axis: ±1.
    dir: f32,
    /// dp along the fling that the content shows: it never goes back.
    travelled: f32,
    /// The latest speed known, in dp/s: the start speed until the first report.
    speed: f32,
    /// The latest report followed: seen again, it is no new report.
    last: Option<FlingSample>,
}

impl Glide {
    /// A glide from the offset `from` at `v` dp/s (the sign is the direction).
    pub(super) fn new(from: f32, v: f32) -> Glide {
        Glide {
            from,
            dir: v.signum(),
            travelled: 0.0,
            speed: v.abs(),
            last: None,
        }
    }

    /// The glide with its base moved by `delta` dp: the distance along it, its speed and the
    /// last report stay, so it goes on from the moved base as the host's fling does.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "no list keeps its rows still by a shift today")
    )]
    pub(super) fn shifted(self, delta: f32) -> Glide {
        Glide {
            from: self.from + delta,
            ..self
        }
    }
}

impl Scroll {
    /// One frame of the glide `g`, `dt_ms` after the last: to the host's `report` when it is
    /// new; with none, on at the last speed for the frame's time. A `Finished` report ends it at
    /// its distance (its speed, near 0, goes nowhere); a `Dropped` one, or a state this view does
    /// not know, ends it where it shows. Returns whether it is still moving.
    pub(super) fn follow(
        &mut self,
        g: Glide,
        report: Option<FlingSample>,
        dt_ms: f32,
        start_host: &mut StartHost<'_>,
    ) -> bool {
        let Some(r) = report.filter(|&r| Some(r) != g.last) else {
            let travelled = g.travelled + g.speed * dt_ms / 1_000.0;
            return self.glide_to(g, travelled, g.speed, dt_ms, start_host);
        };
        let g = Glide { last: Some(r), ..g };
        match r.state {
            FlingState::Moving => self.glide_to(g, r.travelled, r.speed, dt_ms, start_host),
            FlingState::Finished => {
                let moving = self.glide_to(g, r.travelled, r.speed, dt_ms, start_host);
                if self.gliding() {
                    self.motion = Motion::Idle;
                    return false;
                }
                moving
            }
            _ => {
                self.motion = Motion::Idle;
                false
            }
        }
    }

    /// Shows the glide `g` at `travelled` dp along it (or where it shows, if that is further),
    /// moving at `speed` dp/s, `dt_ms` after the point it showed. Past an edge, the bounce takes
    /// over. Returns whether it is still moving.
    fn glide_to(
        &mut self,
        g: Glide,
        travelled: f32,
        speed: f32,
        dt_ms: f32,
        start_host: &mut StartHost<'_>,
    ) -> bool {
        let travelled = travelled.max(g.travelled);
        let at = g.from + g.dir * travelled;
        if !self.in_range(at) {
            return self.glide_into_edge(g, travelled, speed, dt_ms, start_host);
        }
        self.offset = at;
        self.motion = Motion::Gliding(Glide {
            travelled,
            speed,
            ..g
        });
        true
    }

    /// The glide crossed an edge between the point it showed (`g`) and `travelled` dp at
    /// `speed`: the crossing is placed between the two by linear interpolation (spec §6), the
    /// content goes to the edge, and the spring takes the speed there for the rest of the
    /// frame. The view stops the host's fling, as the content no longer glides.
    fn glide_into_edge(
        &mut self,
        g: Glide,
        travelled: f32,
        speed: f32,
        dt_ms: f32,
        start_host: &mut StartHost<'_>,
    ) -> bool {
        let edge = (g.from + g.dir * travelled).clamp(0.0, self.max);
        let to_edge = (edge - g.from) * g.dir;
        let span = travelled - g.travelled;
        let share = if span > 0.0 {
            ((to_edge - g.travelled) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let v = g.speed + share * (speed - g.speed);
        let left = (1.0 - share) * segment_ms(span, g.speed, speed, dt_ms);
        self.offset = edge;
        self.settle(g.dir * v) && self.advance_by(left, None, start_host)
    }
}

/// How long the glide took to travel `span` dp, going from `v0` to `v1` dp/s: the frame's
/// `dt_ms`, or less when the distance and the mean speed say so. The first report after a
/// release counts from the platform's start, which comes a few ms after the `Up` (probe P2),
/// while the frame's time counts from the `Up`.
fn segment_ms(span: f32, v0: f32, v1: f32, dt_ms: f32) -> f32 {
    let mean = (v0 + v1) / 2.0;
    if mean > 0.0 {
        dt_ms.min(span / mean * 1_000.0)
    } else {
        dt_ms
    }
}
