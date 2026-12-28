//! Scroll input from a mouse wheel or a trackpad. It is no pointer input: it has no down and no up,
//! and never enters the gesture arena. [`App::scroll_input`](crate::App::scroll_input) sends it to
//! the handlers of [`BuildCx::on_scroll_input`](crate::BuildCx::on_scroll_input).

#[cfg(test)]
mod tests;

use crate::element::ElementId;
use crate::gesture::Axis;

/// The phase of a scroll. A wheel notch is one [`ScrollInputPhase::Step`]. A trackpad scroll is a
/// [`ScrollInputPhase::Begin`], any number of [`ScrollInputPhase::Update`]s and one
/// [`ScrollInputPhase::End`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum ScrollInputPhase {
    /// A wheel notch, applied at once.
    Step,
    /// A trackpad scroll started. Its deltas are those of the first move. They choose the axis,
    /// vertical for (0, 0), and tell a handler which way the scroll goes, but they are not applied:
    /// the host sends the first move again as an [`ScrollInputPhase::Update`]. A host that does not
    /// know the first move yet waits for it.
    Begin,
    /// A trackpad scroll moved.
    Update,
    /// A trackpad scroll ended.
    End {
        /// The release velocity in px/s: horizontal, then vertical.
        velocity: [f32; 2],
    },
}

/// A scroll of a wheel or a trackpad at a position, in physical px.
///
/// The deltas say how the content moves, like those of a drag: a positive `dy_px` moves it down and
/// a positive `dx_px` right. Platforms that apply the user's natural-scrolling setting already
/// report them this way.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ScrollInput {
    /// The pointer's distance from the surface's left, in physical px.
    pub x_px: f32,
    /// The pointer's distance from the surface's top, in physical px.
    pub y_px: f32,
    /// Horizontal scroll in physical px.
    pub dx_px: f32,
    /// Vertical scroll in physical px.
    pub dy_px: f32,
    /// When it happened, in ns on the monotonic clock that frame times use.
    pub time_ns: i64,
    /// The phase of the scroll.
    pub phase: ScrollInputPhase,
}

impl ScrollInput {
    /// A scroll at (`x_px`, `y_px`) by (`dx_px`, `dy_px`), in physical px, at `time_ns` on the
    /// monotonic clock.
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

    /// Whether every number is finite, also in dp: a large px value can overflow at a scale below
    /// 1.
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

    /// Vertical when the deltas are equal.
    pub(crate) fn larger_axis(&self) -> Axis {
        if self.dy_px.abs() >= self.dx_px.abs() {
            Axis::Vertical
        } else {
            Axis::Horizontal
        }
    }

    /// What a handler along `axis` gets, in dp.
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

/// What a scroll handler gets: a [`ScrollInput`] along the handler's axis, in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum AxisScroll {
    /// A wheel notch: move the content by `delta_dp` at once.
    Step {
        /// The distance in dp.
        delta_dp: f32,
    },
    /// A trackpad scroll started. Stop any motion of the content. Return true to take the whole
    /// scroll, or false to pass it to the element around.
    ///
    /// Take it when the content can move in the direction of `delta_dp`. When no handler takes it,
    /// it is offered again with a `delta_dp` of 0, from the outermost handler inward. Take that one
    /// if there is anything to scroll, so that a view at its edge can still stretch.
    Begin {
        /// The first move in dp, or 0 for no direction.
        delta_dp: f32,
    },
    /// A trackpad scroll moved.
    Update {
        /// The distance in dp.
        delta_dp: f32,
    },
    /// A trackpad scroll ended: fling, or settle.
    End {
        /// The release velocity in dp/s.
        velocity_dp: f32,
    },
}

/// The element that took a trackpad scroll's `Begin`, and the axis it took it along.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    pub element: ElementId,
    pub axis: Axis,
}

#[derive(Default)]
pub(crate) struct ScrollRouting {
    /// The hit path of the last input, kept for its capacity.
    pub path: Vec<ElementId>,
    /// The trackpad scroll in progress.
    pub held: Option<Held>,
}
