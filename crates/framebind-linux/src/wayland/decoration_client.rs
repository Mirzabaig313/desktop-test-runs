//! The Wayland side of the window's own frame, which `wayland::decorations` decides.
//!
//! A press on a resize edge goes to the compositor and not to the app. When a move or resize
//! starts, the compositor sends the window a leave, which ends the app's press.

use wayland_client::protocol::wl_pointer;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_protocols::xdg::shell::client::xdg_toplevel;

use crate::dbus::SettingsSlot;
use crate::wayland::client::{State, WindowState};
use crate::wayland::decorations::{SeatSerial, ToplevelCall};
use crate::wayland::window::WindowId;
use framebind_host::driver::Guarded;

impl WindowState {
    /// Applies the frame state at the end of a configure, and logs a change of who draws the frame.
    pub(super) fn frame_configured(&mut self) {
        if self.decorations.apply() {
            (self.driver.errors())(self.decorations.mode_line());
        }
        self.frame_to_app();
    }

    /// Tells the app the window's state and the top inset for its header bar. True if either
    /// changed and a frame is needed. The inset depends on the density.
    pub(super) fn frame_to_app(&mut self) -> bool {
        let frame = self.decorations.window_frame(self.buttons);
        let core = &mut self.driver.core;
        core.window_frame(frame) | self.decorations.set_inset(core)
    }

    /// Applies the settings from the D-Bus thread. True if one changed and a frame is needed.
    pub(super) fn settings_arrived(&mut self, slot: &SettingsSlot) -> bool {
        let Some(settings) = slot.take() else {
            return false;
        };
        let changed = settings.apply(&mut self.driver);
        self.buttons = settings.buttons();
        self.frame_to_app() | changed
    }

    /// Carries out what the app asked of its window. Must run while the press behind the request is
    /// still held. `last` is the last press, for the window menu.
    pub(super) fn drain_window_requests(&mut self, seat: Option<&WlSeat>, last: Option<u32>) {
        let requests = self.driver.core.app_mut().take_window_requests();
        for request in requests {
            if let Some(call) = self.decorations.call_for_request(request, last) {
                self.carry_out(seat, call);
            }
        }
    }

    /// Sends `call` to the compositor. Does nothing after the close, when the objects are gone.
    pub(super) fn carry_out(&mut self, seat: Option<&WlSeat>, call: ToplevelCall) {
        if self.driver.is_closed() {
            return;
        }
        let toplevel = &self.toplevel;
        match (call, seat) {
            (ToplevelCall::Move { serial }, Some(seat)) => toplevel._move(seat, serial),
            (ToplevelCall::Resize { serial, edge }, Some(seat)) => {
                if let Ok(edge) = xdg_toplevel::ResizeEdge::try_from(edge.protocol_value()) {
                    toplevel.resize(seat, serial, edge);
                }
            }
            (ToplevelCall::WindowMenu { serial, x, y }, Some(seat)) => {
                toplevel.show_window_menu(seat, serial, x, y);
            }
            (ToplevelCall::SetMinimized, _) => toplevel.set_minimized(),
            (ToplevelCall::SetMaximized, _) => toplevel.set_maximized(),
            (ToplevelCall::UnsetMaximized, _) => toplevel.unset_maximized(),
            (ToplevelCall::Close, _) => self.close_asked = true,
            // The press went away with the seat.
            (ToplevelCall::Move { .. } | ToplevelCall::Resize { .. }, None)
            | (ToplevelCall::WindowMenu { .. }, None) => {}
        }
    }
}

impl State {
    /// Updates the frame for a pointer event before the app gets it. `left` lost the pointer and
    /// `over` has it.
    pub(super) fn frame_follows_pointer(
        &mut self,
        left: Option<WindowId>,
        over: Option<WindowId>,
        event: &wl_pointer::Event,
    ) {
        if let Some(window) = left.and_then(|id| self.window.find(id)) {
            window.decorations.seat_event(SeatSerial::Leave);
            window.decorations.pointer_at(None);
        }
        let Some(window) = over.and_then(|id| self.window.find(id)) else {
            return;
        };
        let decorations = &mut window.decorations;
        match *event {
            wl_pointer::Event::Enter {
                surface_x,
                surface_y,
                ..
            } => {
                decorations.seat_event(SeatSerial::Enter);
                decorations.pointer_at(Some((surface_x, surface_y)));
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => decorations.pointer_at(Some((surface_x, surface_y))),
            _ => {}
        }
    }

    /// Shows the resize cursor over an edge and the app's cursor elsewhere. Call it after the app
    /// handled a pointer event and after a configure.
    pub(super) fn frame_cursor(&mut self, over: Option<WindowId>) {
        let Some(window) = over.and_then(|id| self.window.find(id)) else {
            return;
        };
        if let Some(change) = window.decorations.edge_cursor(&mut window.driver) {
            self.process.seat.show_cursor(change);
        }
    }
}
