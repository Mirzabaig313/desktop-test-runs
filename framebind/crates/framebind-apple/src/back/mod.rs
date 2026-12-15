//! The Back swipe, of the left-edge pan and of a two-finger trackpad scroll: one rule that turns
//! the shell's phases into the back events the app takes. The shell sends the gesture's own
//! numbers (the move since the last call, the release speed) and decides nothing; whether a swipe
//! goes back is decided here, and a trackpad scroll's first move picks the gesture here too.

use framebind_core::{BackEdge, BackEvent, ScrollInput, ScrollInputPhase};

use crate::codes::{
    BACK_CANCELLED, BACK_INVOKED, BACK_PROGRESS, BACK_STARTED, EDGE_LEFT, EDGE_NONE, EDGE_RIGHT,
    SWIPE_BEGIN, SWIPE_CANCEL, SWIPE_END, SWIPE_MOVE,
};

/// How far across the layer a swipe must be at its end to go back: half the layer's width.
pub(crate) const BACK_INVOKE_FRACTION: f32 = 0.5;

/// The release speed to the right, in dp/s, from which a swipe goes back whatever its length:
/// about 500 points a second, the iOS host design's §5.4.
pub(crate) const MIN_BACK_RELEASE_DP_PER_S: f32 = 500.0;

/// Whether every value in `values_px` is still finite once divided by `density` px per dp: a
/// finite px value near the largest `f32` overflows at a density below 1. The twin of the core's
/// private check of a scroll input (`ScrollInput::is_usable`), which refuses the same values; the
/// trackpad swipe asks it before a begin is offered to the app, and before a move or an end
/// is added to a swipe's sum or speed.
pub(crate) fn finite_in_dp(values_px: &[f32], density: f32) -> bool {
    values_px.iter().all(|px| (px / density).is_finite())
}

/// Whether `input` is a trackpad begin that may be a Back swipe, by what it carries: a begin,
/// finite in dp at `density` px per dp, that moves more across than down and to the right (the
/// content would move right, which is Back; to the left there is no forward). The host adds
/// whether trackpad Back is on and whether the app can go back, and asks the app's scroll views
/// before it starts a swipe.
pub(crate) fn is_swipe_begin(input: &ScrollInput, density: f32) -> bool {
    input.phase == ScrollInputPhase::Begin
        && finite_in_dp(&[input.x_px, input.y_px, input.dx_px, input.dy_px], density)
        && input.dx_px.abs() > input.dy_px.abs()
        && input.dx_px > 0.0
}

/// One phase of a left-edge pan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SwipePhase {
    /// The pan began.
    Begin,
    /// It moved.
    Move,
    /// It ended.
    End,
    /// The system cancelled or failed it.
    Cancel,
}

impl SwipePhase {
    /// The phase the shell's `FRAMEBIND_SWIPE_*` code names, or `None` for any other number.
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

/// The values of one `framebind_host_back_swipe` call after the checks of [`SwipeArgs::checked`].
pub(crate) struct CheckedSwipe {
    pub(crate) phase: SwipePhase,
    pub(crate) dx_px: f32,
    pub(crate) vx_px_per_s: f32,
}

/// The values of one `framebind_host_back_swipe` call, as the shell passed them.
#[derive(Clone, Copy)]
pub(crate) struct SwipeArgs {
    pub(crate) phase: i32,
    pub(crate) dx_px: f32,
    pub(crate) vx_px_per_s: f32,
}

impl SwipeArgs {
    /// The phase and the numbers, or `None` for a phase the header does not name and for a move,
    /// a begin or an end with a value that is not finite. A cancel reads no value, so one that
    /// is not finite does not stop it: a cancel always gets through.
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

/// The `framebind_host_back` codes of `event`: the kind, the progress and the edge. `None` for
/// an event [`BackSwipe::step`] never gives.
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

/// Where a left-edge pan is: not begun, or begun and the sum of its moves in px.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BackSwipe {
    /// The moves added since the begin, in px; `None` while no swipe runs.
    sum_px: Option<f32>,
}

impl BackSwipe {
    /// Whether the app was told a swipe started and not that it ended.
    pub(crate) fn is_running(&self) -> bool {
        self.sum_px.is_some()
    }

    /// One phase of the pan on a layer `width_px` wide at `density` physical px per dp, with
    /// `can_go_back` the app's answer. The event the app gets, or `None` when the phase gives it
    /// none.
    ///
    /// - A begin gives `Started` from the left edge when the app can go back, and nothing when
    ///   it cannot. A begin while a swipe runs ends that swipe with `Cancelled` and starts none;
    ///   the caller begins again for the new one.
    /// - A move adds `dx_px` and gives `Progress`: the sum over the width, clamped to 0..=1.
    /// - An end gives `Invoked` when the sum is at least [`BACK_INVOKE_FRACTION`] of the width or
    ///   `vx_px_per_s` (positive to the right) is at least [`MIN_BACK_RELEASE_DP_PER_S`], and
    ///   `Cancelled` otherwise.
    /// - A cancel gives `Cancelled`, whatever the sum and the speed.
    /// - A move or an end with no swipe running gives nothing, and so does a cancel.
    /// - With a `width_px` of 0 (no layer) every phase but a cancel gives nothing and changes
    ///   nothing: the fraction would be NaN, and `NaN.clamp(0, 1)` is NaN.
    ///
    /// The values are finite: the export checks them. A cancel reads none.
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

/// `sum_px` over `width_px`, clamped to 0..=1. `width_px` is above 0.
fn fraction_of(sum_px: f32, width_px: u32) -> f32 {
    (sum_px / width_px as f32).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests;
