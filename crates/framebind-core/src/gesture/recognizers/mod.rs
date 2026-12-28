//! The recognizers on a hit path, and the rules each one decides by.

use crate::element::{ElementId, Tree};
use crate::gesture::Axis;

/// A press inside a [`scrollable`](crate::BuildCx::set_scrollable) shows after this long.
pub(crate) const PRESS_DELAY_MS: u32 = 100;
/// How long a press must be held within the slop to be a long press, in ms.
pub const LONG_PRESS_MS: u32 = 500;
/// The longest time between a tap's `Up` and the second `Down` of a double tap, in ns. Android's
/// `DOUBLE_TAP_TIMEOUT`.
pub const DOUBLE_TAP_NS: i64 = 300_000_000;
/// The second `Down` of a double tap is less than this far from the first. Android's
/// `DOUBLE_TAP_SLOP`.
pub(crate) const DOUBLE_TAP_SLOP_DP: f32 = 100.0;

/// The recognizers on one hit path at the `Down`.
#[derive(Default)]
pub(crate) struct Participants {
    /// The nearest element with a tap or press handler.
    pub press: Option<ElementId>,
    /// Whether `press` has a double-tap handler.
    pub double_tap: bool,
    /// The nearest element with a long-press handler.
    pub long_press: Option<ElementId>,
    /// Whether `long_press` goes on as a drag once it wins.
    pub long_press_drag: bool,
    /// Every element with a pan handler and its axis, innermost first.
    pub pans: Vec<(ElementId, Axis)>,
    /// Whether some element on the path is a scroll container.
    pub scrollable: bool,
    /// The elements whose `on_down` swallowed the touch, innermost first. Filled in by the app.
    pub swallowers: Vec<ElementId>,
}

/// The recognizers on `path`, which goes from the target to the root.
pub(crate) fn participants(tree: &Tree, path: &[ElementId]) -> Participants {
    let mut p = Participants::default();
    for &id in path {
        let Some(e) = tree.elements.get(id) else {
            continue;
        };
        if p.press.is_none()
            && (e.rare.on_tap.is_some()
                || e.rare.on_tap_at.is_some()
                || e.rare.on_double_tap_at.is_some()
                || e.rare.on_press.is_some())
        {
            p.press = Some(id);
            p.double_tap = e.rare.on_double_tap_at.is_some();
        }
        if p.long_press.is_none()
            && (e.rare.on_long_press.is_some() || e.rare.on_long_press_at.is_some())
        {
            p.long_press = Some(id);
            p.long_press_drag = e.rare.on_long_press_drag.is_some();
        }
        if e.rare.on_pan.is_some() {
            p.pans.push((id, e.rare.pan_axis));
        }
        p.scrollable |= e.scrollable;
    }
    p
}

/// Whether a pan along `axis` claims a pointer that moved `(dx, dy)`: more than `slop` along the
/// axis and, for a single axis, more along it than across it.
pub(crate) fn pan_claims(axis: Axis, dx: f32, dy: f32, slop: f32) -> bool {
    let (ax, ay) = (dx.abs(), dy.abs());
    match axis {
        Axis::Horizontal => ax > slop && ax > ay,
        Axis::Vertical => ay > slop && ay > ax,
        Axis::Both => dx.hypot(dy) > slop,
    }
}

/// Whether `at` is more than `slop` from `start`.
pub(crate) fn beyond(start: (f32, f32), at: (f32, f32), slop: f32) -> bool {
    (at.0 - start.0).hypot(at.1 - start.1) > slop
}

/// Whether `at` is less than `slop` from `start`. Strict, as on Android.
pub(crate) fn near(start: (f32, f32), at: (f32, f32), slop: f32) -> bool {
    (at.0 - start.0).hypot(at.1 - start.1) < slop
}

#[cfg(test)]
mod tests;
