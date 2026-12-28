//! Gestures: tap, press, long press and pan, and the arena that decides which one wins a touch.
//!
//! On `Down`, every recognizer from the touched element up to the root joins the arena:
//!
//! - A pan claims once the pointer moves more than 8 dp along its axis. The innermost claiming pan
//!   wins and ends the press without a tap.
//! - A long press wins after 500 ms within 8 dp. With `on_long_press_drag`, the later moves go to
//!   that handler.
//! - A tap wins on an `Up` within 8 dp when nothing else has. The first tap of a double tap fires
//!   at once, since no timer waits for the second.
//! - Under a `scrollable` element the press shows after 100 ms, so a drag never flashes a
//!   highlight.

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
    /// Claims a drag past the slop that moves more sideways than up or down.
    Horizontal,
    /// Claims a drag past the slop that moves more up or down than sideways.
    Vertical,
    /// Claims any drag past the slop.
    Both,
}

/// Where a pan is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PanPhase {
    /// The pan won the gesture.
    Start,
    /// The pointer moved.
    Update,
    /// The pointer lifted. The event carries the release velocity.
    End,
    /// The platform cancelled the gesture, or a new one started.
    Cancel,
}

/// One step of a pan.
///
/// Distances and velocities are in screen dp, whatever scale the element is drawn at (see
/// [`zoom`](PanEvent::zoom)). `Start` already carries the distance the pointer moved to claim the
/// pan. The velocity is measured over the last 100 ms and is 0 except on `End`.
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
    /// The pointer's x in the element's local dp, from where the element was last painted.
    pub x: f32,
    /// The pointer's y in the element's local dp, from where the element was last painted.
    pub y: f32,
    /// How much larger the element is drawn than laid out, by a [scale](crate::Transform::scale) on
    /// it or an ancestor. 1 when there is none.
    ///
    /// An element that moves its children by the finger's distance with
    /// [`bind_transform`](crate::BuildCx::bind_transform) divides `dx`, `dy`, `vx` and `vy` by it.
    pub zoom: f32,
}
