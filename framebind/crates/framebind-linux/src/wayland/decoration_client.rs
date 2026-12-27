//! The window's own frame on the Wayland connection (`wayland::decorations` decides it): the
//! inset set at each configure, the pointer's place over the window, the resize edges along the
//! border with their cursor, and the requests carried out on the `xdg_toplevel`. The seat's
//! presses come in with their serials through `seat_client` (`decorations::route_serial`).
//!
//! A press on a resize edge goes to the compositor and never to the app; every other event goes
//! on to the app as before. A move or a resize takes the pointer: the compositor sends the
//! window a leave, which ends what the app held of the press (`wayland::pointer`).

use wayland_client::protocol::wl_pointer;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_protocols::xdg::shell::client::xdg_toplevel;

use crate::dbus::SettingsSlot;
use crate::wayland::client::{State, WindowState};
use crate::wayland::decorations::{SeatSerial, ToplevelCall};
use crate::wayland::window::WindowId;
use framebind_host::driver::Guarded;

impl WindowState {
    /// A configure sequence ended: its frame state applies, and a change of who draws the frame
    /// is logged.
    pub(super) fn frame_configured(&mut self) {
        if self.decorations.apply() {
            (self.driver.errors())(self.decorations.mode_line());
        }
        self.frame_to_app();
    }

    /// Tells the app the window's state and sets the top inset its header bar fills (the bar's
    /// height at the window's density, so again after a configure that changed the scale).
    /// True when either changed: a frame is then owed.
    pub(super) fn frame_to_app(&mut self) -> bool {
        let frame = self.decorations.window_frame(self.buttons);
        let core = &mut self.driver.core;
        core.window_frame(frame) | self.decorations.set_inset(core)
    }

    /// The settings the D-Bus thread sent since the last take, written into the app: the
    /// system's settings, and the desktop's button layout into the window's frame. True when one
    /// changed, so a frame is owed; a take with nothing new changes nothing.
    pub(super) fn settings_arrived(&mut self, slot: &SettingsSlot) -> bool {
        let Some(settings) = slot.take() else {
            return false;
        };
        let changed = settings.apply(&mut self.driver);
        self.buttons = settings.buttons();
        self.frame_to_app() | changed
    }

    /// Carries out the window requests the app queued in its last call, while the press that
    /// made one is held; `last` is the seat's last press, for the window menu.
    pub(super) fn drain_window_requests(&mut self, seat: Option<&WlSeat>, last: Option<u32>) {
        let requests = self.driver.core.app_mut().take_window_requests();
        for request in requests {
            if let Some(call) = self.decorations.call_for_request(request, last) {
                self.carry_out(seat, call);
            }
        }
    }

    /// Carries out `call` on the toplevel with `seat`, the seat of the press it names. Nothing
    /// after the window's close: its objects are gone.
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
            // No seat: the press it names is gone with it.
            (ToplevelCall::Move { .. } | ToplevelCall::Resize { .. }, None)
            | (ToplevelCall::WindowMenu { .. }, None) => {}
        }
    }
}

impl State {
    /// The frame's part of a pointer `event`, before the app's: the window `left` lost the
    /// pointer, and `over` has it, where the event puts it. The presses and releases of its
    /// buttons come through the seat's serials (`seat_client`, `decorations::route_serial`).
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

    /// After the app had a pointer event, and after a configure of the window `over`: over a
    /// resize edge the edge's cursor shows, and elsewhere the app's.
    pub(super) fn frame_cursor(&mut self, over: Option<WindowId>) {
        let Some(window) = over.and_then(|id| self.window.find(id)) else {
            return;
        };
        if let Some(change) = window.decorations.edge_cursor(&mut window.driver) {
            self.process.seat.show_cursor(change);
        }
    }
}
