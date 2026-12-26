//! Scroll input from the platform: a mouse wheel and a trackpad's two-finger scroll. It is not
//! pointer input: it has no down and no up, so it never enters the gesture arena and never
//! taps. [`App::scroll_input`](crate::App::scroll_input) routes it to the handlers made with
//! [`BuildCx::on_scroll_input`](crate::BuildCx::on_scroll_input).

#[cfg(test)]
mod tests;

use crate::element::ElementId;
use crate::gesture::Axis;

/// Where a scroll input is in its scroll.
///
/// A wheel notch is one [`ScrollInputPhase::Step`]. A trackpad's continuous scroll is a
/// [`ScrollInputPhase::Begin`], any number of [`ScrollInputPhase::Update`]s and one
/// [`ScrollInputPhase::End`]. More phases may come.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum ScrollInputPhase {
    /// A wheel notch (or any scroll with no gesture around it): applied at once.
    Step,
    /// A trackpad scroll started. Its deltas are those of the scroll's first move (a host with
    /// no move to send waits for the first non-zero delta before it sends the `Begin`): they pick
    /// the axis the scroll goes along, and with it the handler, tell a handler which way the
    /// scroll goes (a view at its edge refuses a move towards it), and are not applied. A delta
    /// of (0, 0) picks the vertical axis. The first move is the next [`ScrollInputPhase::Update`].
    Begin,
    /// A trackpad scroll moved.
    Update,
    /// A trackpad scroll ended, with the release velocity in px/s, x then y.
    End {
        /// The release velocity in px/s: horizontal, then vertical.
        velocity: [f32; 2],
    },
}

/// A scroll input from the platform: a wheel or trackpad scroll at a position, in physical px.
/// Build it with [`ScrollInput::new`]; more fields may come.
///
/// The deltas are the way the content moves, as a drag's are: a positive `dy_px` moves the
/// content down, a positive `dx_px` moves it right. A host sends the deltas as the content
/// moves; where the platform's deltas already follow the user's setting (natural scrolling),
/// it sends them as they come.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ScrollInput {
    /// Horizontal position of the pointer in physical px from the surface's left.
    pub x_px: f32,
    /// Vertical position of the pointer in physical px from the surface's top.
    pub y_px: f32,
    /// Horizontal scroll in physical px.
    pub dx_px: f32,
    /// Vertical scroll in physical px.
    pub dy_px: f32,
    /// When it happened, in ns on the host's monotonic clock (the clock frame times use).
    pub time_ns: i64,
    /// Where it is in its scroll.
    pub phase: ScrollInputPhase,
}

impl ScrollInput {
    /// A scroll input at (`x_px`, `y_px`) moving by (`dx_px`, `dy_px`), all in physical px from
    /// the surface's top-left, at `time_ns` on the host's monotonic clock, in `phase`.
    #[must_use]
    pub const fn new(
        x_px: f32,
        y_px: f32,
        dx_px: f32,
        dy_px: f32,
        time_ns: i64,
        phase: ScrollInputPhase,
    ) -> ScrollInput {
        ScrollInput {
            x_px,
            y_px,
            dx_px,
            dy_px,
            time_ns,
            phase,
        }
    }

    /// Every number in it is finite, and still finite in dp at `scale` px per dp (a finite px
    /// value near the largest `f32` overflows when divided by a scale below 1): the host's
    /// values are checked before they reach a handler.
    pub(crate) fn is_usable(&self, scale: f32) -> bool {
        let velocity = match self.phase {
            ScrollInputPhase::End { velocity } => velocity,
            ScrollInputPhase::Step | ScrollInputPhase::Begin | ScrollInputPhase::Update => [0.0; 2],
        };
        [self.x_px, self.y_px, self.dx_px, self.dy_px]
            .into_iter()
            .chain(velocity)
            .all(|px| (px / scale).is_finite())
    }

    /// The axis its delta is larger along: vertical when they are equal.
    pub(crate) fn larger_axis(&self) -> Axis {
        if self.dy_px.abs() >= self.dx_px.abs() {
            Axis::Vertical
        } else {
            Axis::Horizontal
        }
    }

    /// What a handler along `axis` (horizontal or vertical) gets, in dp at `scale` px per dp.
    pub(crate) fn along(&self, axis: Axis, scale: f32) -> AxisScroll {
        let horizontal = axis == Axis::Horizontal;
        let delta = if horizontal { self.dx_px } else { self.dy_px };
        match self.phase {
            ScrollInputPhase::Step => AxisScroll::Step {
                delta_dp: delta / scale,
            },
            ScrollInputPhase::Begin => AxisScroll::Begin {
                delta_dp: delta / scale,
            },
            ScrollInputPhase::Update => AxisScroll::Update {
                delta_dp: delta / scale,
            },
            ScrollInputPhase::End { velocity } => AxisScroll::End {
                velocity_dp: velocity[usize::from(!horizontal)] / scale,
            },
        }
    }
}

/// What a scroll handler gets: a [`ScrollInput`] along the handler's own axis, in dp and dp/s.
/// More kinds may come.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum AxisScroll {
    /// A wheel notch: move the content by `delta_dp` at once.
    Step {
        /// The scroll along the axis, in dp.
        delta_dp: f32,
    },
    /// A trackpad scroll started: stop what moves the content. Return true to take the whole
    /// scroll, false to pass it to the element around.
    ///
    /// `delta_dp` is the first move along the axis, in dp: a handler takes the begin when it can
    /// move in that direction. A `delta_dp` of 0 means no direction: the begin had no move, or
    /// no handler took it with its move and it is offered once more to the handlers along the
    /// axis, outermost first ([`App::scroll_input`](crate::App::scroll_input)), and the first
    /// that has anything to scroll takes it, so a view with nothing around it that can scroll
    /// still stretches at its edge.
    Begin {
        /// The first move along the axis, in dp: 0 for no direction.
        delta_dp: f32,
    },
    /// A trackpad scroll moved by `delta_dp`.
    Update {
        /// The scroll along the axis, in dp.
        delta_dp: f32,
    },
    /// A trackpad scroll ended; fling with `velocity_dp`, or settle.
    End {
        /// The release velocity along the axis, in dp/s.
        velocity_dp: f32,
    },
}

/// The scroll a trackpad gesture holds until its `End`: the element that took its `Begin`, and
/// the axis it took it along (horizontal or vertical).
#[derive(Clone, Copy)]
pub(crate) struct Held {
    pub element: ElementId,
    pub axis: Axis,
}

/// What the app keeps between scroll inputs.
#[derive(Default)]
pub(crate) struct ScrollRouting {
    /// The hit path of the last input that needed one, kept so that an event makes no new
    /// list once it has room.
    pub path: Vec<ElementId>,
    /// The trackpad scroll in progress, if any.
    pub held: Option<Held>,
}
