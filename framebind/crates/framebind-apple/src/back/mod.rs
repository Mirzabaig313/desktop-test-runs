//! The rule of the Back swipe, for the left-edge pan and the two-finger trackpad scroll. The shell
//! sends moves and speeds, and this decides whether they go back.

use framebind_core::{BackEdge, BackEvent, ScrollInput, ScrollInputPhase};

use crate::codes::{
    BACK_CANCELLED, BACK_INVOKED, BACK_PROGRESS, BACK_STARTED, EDGE_LEFT, EDGE_NONE, EDGE_RIGHT,
    SWIPE_BEGIN, SWIPE_CANCEL, SWIPE_END, SWIPE_MOVE,
};

/// How far across the layer a swipe has to end to go back.
pub(crate) const BACK_INVOKE_FRACTION: f32 = 0.5;

/// The release speed to the right from which a swipe of any length goes back.
pub(crate) const MIN_BACK_RELEASE_DP_PER_S: f32 = 500.0;

/// Whether every value is still finite in dp. A px value near the largest `f32` overflows at a
/// density below 1. The core refuses such a scroll input too.
pub(crate) fn finite_in_dp(values_px: &[f32], density: f32) -> bool {
    values_px.iter().all(|px| (px / density).is_finite())
}

/// Whether `input` may start a Back swipe: a begin that moves more across than down, and to the
/// right, since there is no forward.
pub(crate) fn is_swipe_begin(input: &ScrollInput, density: f32) -> bool {
    input.phase == ScrollInputPhase::Begin
        && finite_in_dp(&[input.x_px, input.y_px, input.dx_px, input.dy_px], density)
        && input.dx_px.abs() > input.dy_px.abs()
        && input.dx_px > 0.0
}

/// One phase of a swipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SwipePhase {
    Begin,
    Move,
    End,
    /// The system cancelled it.
    Cancel,
}

impl SwipePhase {
    /// The phase of a `SWIPE_*` code.
    pub(crate) fn from_code(code: i32) -> Option<Self> {
        match code {
            SWIPE_BEGIN => Some(Self::Begin),
            SWIPE_MOVE => Some(Self::Move),
            SWIPE_END => Some(Self::End),
            SWIPE_CANCEL => Some(Self::Cancel),
            _ => None,
        }
    }
}

pub(crate) struct CheckedSwipe {
    pub(crate) phase: SwipePhase,
    pub(crate) dx_px: f32,
    pub(crate) vx_px_per_s: f32,
}

/// The values of one `framebind_host_back_swipe` call, unchecked.
#[derive(Clone, Copy)]
pub(crate) struct SwipeArgs {
    pub(crate) phase: i32,
    pub(crate) dx_px: f32,
    pub(crate) vx_px_per_s: f32,
}

impl SwipeArgs {
    /// `None` for an unknown phase and for a value that is not finite. A cancel reads no value and
    /// always gets through.
    pub(crate) fn checked(self) -> Option<CheckedSwipe> {
        let phase = SwipePhase::from_code(self.phase)?;
        if phase != SwipePhase::Cancel && !(self.dx_px.is_finite() && self.vx_px_per_s.is_finite())
        {
            return None;
        }
        Some(CheckedSwipe {
            phase,
            dx_px: self.dx_px,
            vx_px_per_s: self.vx_px_per_s,
        })
    }
}

/// The kind, the progress and the edge for `framebind_host_back`. `None` for an event that
/// [`BackSwipe::step`] never gives.
pub(crate) fn codes_of(event: BackEvent) -> Option<(i32, f32, i32)> {
    match event {
        BackEvent::Started { edge } => {
            let edge = match edge {
                BackEdge::Left => EDGE_LEFT,
                BackEdge::Right => EDGE_RIGHT,
                _ => EDGE_NONE,
            };
            Some((BACK_STARTED, 0.0, edge))
        }
        BackEvent::Progress { fraction } => Some((BACK_PROGRESS, fraction, EDGE_NONE)),
        BackEvent::Cancelled => Some((BACK_CANCELLED, 0.0, EDGE_NONE)),
        BackEvent::Invoked => Some((BACK_INVOKED, 0.0, EDGE_NONE)),
        _ => None,
    }
}

/// A Back swipe, from its begin to its end.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BackSwipe {
    /// The sum of the moves since the begin. `None` while no swipe runs.
    sum_px: Option<f32>,
}

impl BackSwipe {
    /// Whether the app was told that a swipe started and not yet that it ended.
    pub(crate) fn is_running(&self) -> bool {
        self.sum_px.is_some()
    }

    /// Takes one phase on a layer `width_px` wide and returns the event for the app. The values are
    /// finite, and `vx_px_per_s` is positive to the right.
    ///
    /// An end goes back when the swipe is at least [`BACK_INVOKE_FRACTION`] of the width or as fast
    /// as [`MIN_BACK_RELEASE_DP_PER_S`]. A begin while a swipe runs only cancels that swipe, and
    /// the caller begins again. Without a layer (`width_px` 0) only a cancel does anything, since
    /// the fraction would be NaN.
    pub(crate) fn step(
        &mut self,
        phase: SwipePhase,
        dx_px: f32,
        vx_px_per_s: f32,
        width_px: u32,
        density: f32,
        can_go_back: bool,
    ) -> Option<BackEvent> {
        if phase == SwipePhase::Cancel {
            return self.sum_px.take().map(|_| BackEvent::Cancelled);
        }
        if width_px == 0 {
            return None;
        }
        match (phase, self.sum_px) {
            (SwipePhase::Begin, Some(_)) => {
                self.sum_px = None;
                Some(BackEvent::Cancelled)
            }
            (SwipePhase::Begin, None) => {
                if !can_go_back {
                    return None;
                }
                self.sum_px = Some(0.0);
                Some(BackEvent::Started {
                    edge: BackEdge::Left,
                })
            }
            (SwipePhase::Move, Some(sum_px)) => {
                let sum_px = sum_px + dx_px;
                self.sum_px = Some(sum_px);
                Some(BackEvent::Progress {
                    fraction: fraction_of(sum_px, width_px),
                })
            }
            (SwipePhase::End, Some(sum_px)) => {
                self.sum_px = None;
                let fast = vx_px_per_s / density >= MIN_BACK_RELEASE_DP_PER_S;
                if fast || fraction_of(sum_px, width_px) >= BACK_INVOKE_FRACTION {
                    Some(BackEvent::Invoked)
                } else {
                    Some(BackEvent::Cancelled)
                }
            }
            _ => None,
        }
    }
}

/// `width_px` is above 0.
fn fraction_of(sum_px: f32, width_px: u32) -> f32 {
    (sum_px / width_px as f32).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests;
