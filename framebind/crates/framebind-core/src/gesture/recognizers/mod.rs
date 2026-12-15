//! The recognizers a touch collects from its hit path, and the rules each one decides by.

use crate::element::{ElementId, Tree};
use crate::gesture::Axis;

/// A press inside a [`scrollable`](crate::BuildCx::set_scrollable) shows after this long.
pub(crate) const PRESS_DELAY_MS: f32 = 100.0;
/// How long a press is held, in ms, within the slop, to be a long press: the long press fires
/// at the first frame this long after the `Down`.
pub const LONG_PRESS_MS: u32 = 500;
/// How long after a tap's `Up`, in ns, a second `Down` may come to be a double tap (Android's
/// `DOUBLE_TAP_TIMEOUT`). A second tap that comes later is a plain tap.
pub const DOUBLE_TAP_NS: i64 = 300_000_000;
/// A double tap's second `Down` is less than this far from the first tap's `Down` (Android's
/// `DOUBLE_TAP_SLOP`, checked as `distance² < slop²`).
pub(crate) const DOUBLE_TAP_SLOP_DP: f32 = 100.0;

/// The recognizers on one hit path, taken when the pointer goes down.
#[derive(Default)]
pub(crate) struct Participants {
    /// The nearest element with a tap or press handler: it is pressed and may be tapped.
    pub press: Option<ElementId>,
    /// `press` has a double-tap handler.
    pub double_tap: bool,
    /// The nearest element with a long-press handler.
    pub long_press: Option<ElementId>,
    /// `long_press` goes on as a drag once it wins.
    pub long_press_drag: bool,
    /// Every element with a pan handler, innermost first, with the axis it had at the `Down`.
    pub pans: Vec<(ElementId, Axis)>,
    /// Some element on the path is a scroll container.
    pub scrollable: bool,
    /// The elements whose `on_down` swallowed the touch, innermost first (filled by the app,
    /// not by [`participants`]).
    pub swallowers: Vec<ElementId>,
}

/// The recognizers on `path` (target to root).
pub(crate) fn participants(tree: &Tree, path: &[ElementId]) -> Participants {
    let mut p = Participants::default();
    for &id in path {
        let Some(e) = tree.elements.get(id) else {
            continue;
        };
        if p.press.is_none()
            && (e.on_tap.is_some()
                || e.on_tap_at.is_some()
                || e.on_double_tap_at.is_some()
                || e.on_press.is_some())
        {
            p.press = Some(id);
            p.double_tap = e.on_double_tap_at.is_some();
        }
        if p.long_press.is_none() && (e.on_long_press.is_some() || e.on_long_press_at.is_some()) {
            p.long_press = Some(id);
            p.long_press_drag = e.on_long_press_drag.is_some();
        }
        if e.on_pan.is_some() {
            p.pans.push((id, e.pan_axis));
        }
        p.scrollable |= e.scrollable;
    }
    p
}

/// Whether a pan along `axis` claims a pointer that moved `(dx, dy)` from its start (any unit,
/// with `slop` in the same unit): more than the slop along the axis and, for one axis, more
/// along it than across it.
pub(crate) fn pan_claims(axis: Axis, dx: f32, dy: f32, slop: f32) -> bool {
    let (ax, ay) = (dx.abs(), dy.abs());
    match axis {
        Axis::Horizontal => ax > slop && ax > ay,
        Axis::Vertical => ay > slop && ay > ax,
        Axis::Both => dx.hypot(dy) > slop,
    }
}

/// Whether `at` is more than `slop` from `start`: no longer a tap or a long press.
pub(crate) fn beyond(start: (f32, f32), at: (f32, f32), slop: f32) -> bool {
    (at.0 - start.0).hypot(at.1 - start.1) > slop
}

/// Whether `at` is less than `slop` from `start`, strictly: a second tap exactly
/// [`DOUBLE_TAP_SLOP_DP`] away is no double tap, as on Android.
pub(crate) fn near(start: (f32, f32), at: (f32, f32), slop: f32) -> bool {
    (at.0 - start.0).hypot(at.1 - start.1) < slop
}

#[cfg(test)]
mod tests;
