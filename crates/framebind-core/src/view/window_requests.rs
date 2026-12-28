//! The parts of an app's own window frame that ask the window for something.

use super::BuildCx;
use crate::element::ElementId;
use crate::gesture::{Axis, PanPhase};
use crate::window_request::{WindowRequest, window_queue};

impl BuildCx<'_> {
    /// Makes `e` the window's drag area, such as a header bar. A drag queues
    /// [`WindowRequest::Move`] while the press is still held, a double tap
    /// [`WindowRequest::ToggleMaximize`], and a secondary click [`WindowRequest::ShowWindowMenu`]
    /// at the point of its release. That point is in `e`'s local dp, so `e` should be at the
    /// window's top-left corner.
    ///
    /// Sets `e`'s pan, double tap and secondary click handlers. A child with handlers of its own
    /// takes its presses itself.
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

    /// Makes a tap on `e` queue `request`, for a header bar's close, minimise and maximise buttons.
    /// Sets `e`'s tap handler ([`on_tap`](Self::on_tap)).
    ///
    /// Does nothing for a request other than [`WindowRequest::Minimize`],
    /// [`WindowRequest::ToggleMaximize`] and [`WindowRequest::Close`]. The others need the user's
    /// press and come from [`window_drag_area`](Self::window_drag_area).
    pub fn window_button(&mut self, e: ElementId, request: WindowRequest) {
        if matches!(
            request,
            WindowRequest::Minimize | WindowRequest::ToggleMaximize | WindowRequest::Close
        ) {
            self.on_tap(e, move || window_queue().push(request));
        }
    }
}
