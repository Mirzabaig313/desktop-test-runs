//! Follows a fling that the host runs with its platform's scroller. The content goes where the host
//! reports, moves on at the last speed in a frame without a report, and hands its speed to the
//! bounce at an edge.
//!
//! The reports use the platform's clock, so a late frame shows where the platform's scroller is by
//! then.

use framebind_core::{FlingSample, FlingState};

use super::physics::{Motion, Scroll, StartHost};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Glide {
    from: f32,
    /// 1 or -1.
    dir: f32,
    /// How far along the fling the content is, in dp. It never goes back.
    travelled: f32,
    /// The last known speed, in dp/s.
    speed: f32,
    /// The last report, to tell a new one from it.
    last: Option<FlingSample>,
}

impl Glide {
    /// From the offset `from` at `v` dp/s, whose sign is the direction.
    pub(super) fn new(from: f32, v: f32) -> Glide {
        Glide {
            from,
            dir: v.signum(),
            travelled: 0.0,
            speed: v.abs(),
            last: None,
        }
    }

    /// The same glide from a start moved by `delta` dp.
    pub(super) fn shifted(self, delta: f32) -> Glide {
        Glide {
            from: self.from + delta,
            ..self
        }
    }
}

impl Scroll {
    /// One frame of the glide. Without a new `report` it goes on at the last speed. Returns whether
    /// it still moves.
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

    /// Shows the glide at `travelled` dp, but never further back than it is, or hands over to the
    /// bounce past an edge. Returns whether it still moves.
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

    /// The glide crossed an edge in this frame. The time and the speed of the crossing are
    /// interpolated, and the bounce takes over there for the rest of the frame.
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

/// How long the glide took for `span` dp between the speeds `v0` and `v1`: the frame's `dt_ms` or
/// less. The first report counts from the platform's start, a few ms after the release from which
/// the frame counts.
fn segment_ms(span: f32, v0: f32, v1: f32, dt_ms: f32) -> f32 {
    let mean = (v0 + v1) / 2.0;
    if mean > 0.0 {
        dt_ms.min(span / mean * 1_000.0)
    } else {
        dt_ms
    }
}
