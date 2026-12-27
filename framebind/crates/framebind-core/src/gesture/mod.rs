//! Gestures: tap, press, long press and pan, and the arena that decides which one wins a touch
//! (a list that scrolls against a row that swipes, for one).
//!
//! Recognizers are set per element with [`BuildCx`](crate::BuildCx): `on_tap`, `on_tap_at`,
//! `on_double_tap_at`, `on_press_change`, `on_long_press`, `on_long_press_at`,
//! `on_long_press_drag`, `on_pan` and the `scrollable` marker. On `Down`, every recognizer on
//! the hit path (the touched element up to the root) joins the arena:
//!
//! - a pan claims once the pointer moves more than 8 dp along its axis (mostly along it, for a
//!   one-axis pan); the innermost claiming pan wins, and the others are rejected: the press
//!   ends with `on_press_change(false)` and no tap, and the long press is called off;
//! - a long press wins at 500 ms when the pointer stayed within 8 dp; when its element has
//!   `on_long_press_drag`, the moves after it go there (a long press that goes on as a drag);
//! - a tap wins on `Up` within 8 dp when nothing else won; on an element with a double-tap
//!   handler, a tap whose `Down` comes within 300 ms of the previous tap's `Up` on it, and
//!   less than 100 dp from that tap's `Down`, is a double tap instead (Android's
//!   `DOUBLE_TAP_TIMEOUT` and `DOUBLE_TAP_SLOP`); no timer waits for it, so the first tap
//!   fires at once;
//! - under a `scrollable` element, `on_press_change(true)` waits 100 ms (or the `Up` of a quick
//!   tap), so a drag never flashes a highlight.
//!
//! With only taps and presses on the path, this is the plain press-and-tap of M2a.

mod arena;
mod recognizers;
mod velocity;

#[cfg(test)]
mod tests;

pub(crate) use arena::{Action, Arena, TimerKind};
pub(crate) use recognizers::participants;
pub use recognizers::{DOUBLE_TAP_NS, LONG_PRESS_MS};

/// The directions a pan follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Axis {
    /// Claims a drag that moves more than the slop sideways, and more sideways than up or down.
    Horizontal,
    /// Claims a drag that moves more than the slop up or down, and more up or down than sideways.
    Vertical,
    /// Claims any drag that moves more than the slop.
    Both,
}

/// Where a pan is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PanPhase {
    /// The pan won the arena (the pointer moved past the slop).
    Start,
    /// The pointer moved.
    Update,
    /// The pointer lifted; the event carries the release velocity.
    End,
    /// The gesture was taken away (the platform cancelled it, or a new gesture started).
    Cancel,
}

/// One step of a pan, in dp. `dx` and `dy` are measured from where the pointer went down, so
/// `Start` already carries the slop the pointer moved to claim. `vx` and `vy` are the release
/// velocity in dp/s (least squares over the last 100 ms of samples), set on `End` and 0 on the
/// other phases. `dx`, `dy`, `vx` and `vy` are in screen dp, whatever scale the pan element is
/// drawn at (see [`zoom`](PanEvent::zoom)). `x` and `y` are where the pointer is now, in the
/// pan element's local dp (from its border box's top-left where it was last painted, divided by
/// its zoom, so a pan that moves its own element sees the move).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PanEvent {
    /// Where the pan is.
    pub phase: PanPhase,
    /// Horizontal distance from where the pointer went down, in dp.
    pub dx: f32,
    /// Vertical distance from where the pointer went down, in dp.
    pub dy: f32,
    /// Horizontal release velocity in dp/s, on `End`.
    pub vx: f32,
    /// Vertical release velocity in dp/s, on `End`.
    pub vy: f32,
    /// The pointer's x in the element's local dp.
    pub x: f32,
    /// The pointer's y in the element's local dp.
    pub y: f32,
    /// The factor the element's layout is drawn larger or smaller by: a
    /// [scale](crate::Transform::scale) on it or on an ancestor. 1 when there is none. A
    /// distance on the screen is `zoom` times a distance in the element's own dp, so an element
    /// that moves its children by the finger's distance (a translation bound with
    /// [`bind_transform`](crate::BuildCx::bind_transform)) divides `dx`, `dy`, `vx` and `vy`
    /// by it.
    pub zoom: f32,
}
