//! The parts of an app's own window frame that ask the window for something:
//! [`BuildCx::window_drag_area`] and [`BuildCx::window_button`].

use super::BuildCx;
use crate::element::ElementId;
use crate::gesture::{Axis, PanPhase};
use crate::window_request::{WindowRequest, window_queue};

impl BuildCx<'_> {
    /// Makes `e` the window's drag area, as a header bar is: a drag that starts on it queues a
    /// [`WindowRequest::Move`] once it passes the slop (the press still held, so the host can
    /// hand it to the window manager), a double tap a [`WindowRequest::ToggleMaximize`], and a
    /// secondary click a [`WindowRequest::ShowWindowMenu`] where it was released. That point is
    /// in `e`'s local dp, which is the window's point for a bar at the window's top-left, where a
    /// header bar is.
    ///
    /// It sets `e`'s pan (along [`Axis::Both`]), double tap and secondary click handlers, so a
    /// later call of those replaces this one's. A child with handlers of its own (a button) takes
    /// its presses itself. Nothing is queued while `e` is not shown: an element hidden or laid
    /// out with no size takes no press.
    pub fn window_drag_area(&mut self, e: ElementId) {
        self.on_pan(e, Axis::Both, |event| {
            if event.phase == PanPhase::Start {
                window_queue().push(WindowRequest::Move);
            }
        });
        self.on_double_tap_at(e, |_, _| {
            window_queue().push(WindowRequest::ToggleMaximize);
        });
        self.on_secondary_click_at(e, |x_dp, y_dp| {
            window_queue().push(WindowRequest::ShowWindowMenu { x_dp, y_dp });
        });
    }

    /// Makes a tap on `e` queue `request`, as a header bar's close, minimise and maximise
    /// buttons do: a tap, an accessibility click, or Enter or Space while it has the focus. It
    /// sets `e`'s tap handler ([`on_tap`](Self::on_tap)), replacing an earlier one.
    ///
    /// Only [`WindowRequest::Minimize`], [`WindowRequest::ToggleMaximize`] and
    /// [`WindowRequest::Close`] are taken: a move, a resize and the window menu need the user's
    /// press and come from [`window_drag_area`](Self::window_drag_area). For any of those three
    /// nothing is set.
    pub fn window_button(&mut self, e: ElementId, request: WindowRequest) {
        if matches!(
            request,
            WindowRequest::Minimize | WindowRequest::ToggleMaximize | WindowRequest::Close
        ) {
            self.on_tap(e, move || window_queue().push(request));
        }
    }
}
