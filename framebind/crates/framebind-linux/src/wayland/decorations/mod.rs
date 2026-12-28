//! The window's own frame, for compositors that draw none. GNOME's Mutter has no
//! `zxdg_decoration_manager_v1`, so the app draws the header bar there.
//!
//! This module decides who draws the frame, how high the header bar is, where the window can be
//! resized and which requests go to the `xdg_toplevel`. Mode, states and capabilities are
//! double-buffered and apply at the `xdg_surface.configure`. A move or a resize must name the
//! serial of a press that is still held, so the held presses are tracked here.

use framebind_host::driver::Driver;
use framebind_host::host::HostCore;
use framebind_host::host::viewport::Viewport;
use framebind_host::surface::SurfaceWindow;

use framebind_core::{ButtonLayout, ResizeEdge as CoreEdge, WindowFrame, WindowRequest};

use crate::shell_input::LinuxInput;
use crate::shell_input::seat::SeatEvents;
use crate::wayland::cursor::CursorChange;

use crate::wayland::pointer::BTN_LEFT;
use crate::wayland::seat::Devices;

/// The `min-height` of libadwaita's `headerbar`.
pub(crate) const HEADER_BAR_HEIGHT_DP: f32 = 47.0;

/// The width of the resize border in dp. It lies inside the window and covers the app's content,
/// because the host draws no shadow around it. Hence narrower than GTK's 12.
pub(crate) const RESIZE_BORDER_DP: f64 = 6.0;

/// How far a corner reaches along both edges, in dp. GTK's `RESIZE_HANDLE_CORNER_SIZE`.
pub(crate) const RESIZE_CORNER_DP: f64 = 24.0;

/// `zxdg_toplevel_decoration_v1.mode`: `server_side`.
pub(crate) const MODE_SERVER_SIDE: u32 = 2;

/// Values of `xdg_toplevel.state`.
pub(crate) const STATE_MAXIMIZED: u32 = 1;
pub(crate) const STATE_FULLSCREEN: u32 = 2;
pub(crate) const STATE_ACTIVATED: u32 = 4;
pub(crate) const STATE_TILED_LEFT: u32 = 5;
pub(crate) const STATE_TILED_RIGHT: u32 = 6;
pub(crate) const STATE_TILED_TOP: u32 = 7;
pub(crate) const STATE_TILED_BOTTOM: u32 = 8;
/// The side does not resize. Since `xdg_wm_base` version 7.
pub(crate) const STATE_CONSTRAINED_LEFT: u32 = 10;
pub(crate) const STATE_CONSTRAINED_RIGHT: u32 = 11;
pub(crate) const STATE_CONSTRAINED_TOP: u32 = 12;
pub(crate) const STATE_CONSTRAINED_BOTTOM: u32 = 13;

/// Values of `xdg_toplevel.wm_capabilities`.
const CAPABILITY_WINDOW_MENU: u32 = 1;
const CAPABILITY_MAXIMIZE: u32 = 2;
const CAPABILITY_MINIMIZE: u32 = 4;

/// The `u32` values of an event's array, in native byte order.
fn values(array: &[u8]) -> impl Iterator<Item = u32> + '_ {
    array
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| u32::from_ne_bytes(*v))
}

/// The states of an `xdg_toplevel.configure`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WindowStates {
    pub(crate) maximized: bool,
    pub(crate) fullscreen: bool,
    pub(crate) tiled_left: bool,
    pub(crate) tiled_right: bool,
    pub(crate) tiled_top: bool,
    pub(crate) tiled_bottom: bool,
    /// Whether the header bar is drawn in its active look.
    pub(crate) activated: bool,
    pub(crate) constrained_left: bool,
    pub(crate) constrained_right: bool,
    pub(crate) constrained_top: bool,
    pub(crate) constrained_bottom: bool,
}

impl WindowStates {
    pub(crate) fn of(array: &[u8]) -> WindowStates {
        let mut states = WindowStates::default();
        for state in values(array) {
            match state {
                STATE_MAXIMIZED => states.maximized = true,
                STATE_FULLSCREEN => states.fullscreen = true,
                STATE_TILED_LEFT => states.tiled_left = true,
                STATE_TILED_RIGHT => states.tiled_right = true,
                STATE_TILED_TOP => states.tiled_top = true,
                STATE_TILED_BOTTOM => states.tiled_bottom = true,
                STATE_ACTIVATED => states.activated = true,
                STATE_CONSTRAINED_LEFT => states.constrained_left = true,
                STATE_CONSTRAINED_RIGHT => states.constrained_right = true,
                STATE_CONSTRAINED_TOP => states.constrained_top = true,
                STATE_CONSTRAINED_BOTTOM => states.constrained_bottom = true,
                _ => {}
            }
        }
        states
    }
}

/// Which window actions the compositor supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Capabilities {
    window_menu: bool,
    maximize: bool,
    minimize: bool,
}

impl Default for Capabilities {
    /// Compositors before `xdg_toplevel` version 5 do not say, so every action is offered.
    fn default() -> Capabilities {
        Capabilities {
            window_menu: true,
            maximize: true,
            minimize: true,
        }
    }
}

impl Capabilities {
    fn of(array: &[u8]) -> Capabilities {
        let mut offered = Capabilities {
            window_menu: false,
            maximize: false,
            minimize: false,
        };
        for capability in values(array) {
            match capability {
                CAPABILITY_WINDOW_MENU => offered.window_menu = true,
                CAPABILITY_MAXIMIZE => offered.maximize = true,
                CAPABILITY_MINIMIZE => offered.minimize = true,
                _ => {}
            }
        }
        offered
    }
}

/// The double-buffered state of a configure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FrameState {
    /// Whether the compositor draws the frame.
    server_side: bool,
    states: WindowStates,
    capabilities: Capabilities,
}

/// A seat event that starts or ends a press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SeatSerial {
    /// `button` is an evdev code.
    Press {
        serial: u32,
        button: u32,
    },
    Release {
        button: u32,
    },
    /// The pointer entered or left the window, which ends its presses.
    Enter,
    Leave,
    TouchDown {
        serial: u32,
        id: i32,
    },
    TouchUp {
        id: i32,
    },
    /// The compositor took over all touches.
    TouchCancel,
    /// Counts as the seat's last press, but no request of the frame uses its serial.
    Key {
        serial: u32,
    },
}

impl SeatSerial {
    /// The serial of a press. `None` for an event that ends one.
    pub(crate) const fn press(self) -> Option<u32> {
        match self {
            SeatSerial::Press { serial, .. }
            | SeatSerial::TouchDown { serial, .. }
            | SeatSerial::Key { serial } => Some(serial),
            SeatSerial::Release { .. }
            | SeatSerial::Enter
            | SeatSerial::Leave
            | SeatSerial::TouchUp { .. }
            | SeatSerial::TouchCancel => None,
        }
    }
}

/// Stores the serial of a press in `last` and passes the event to the window's `frame`, which is
/// `None` for an event of no window. Returns the resize to start if the press was on a resize edge.
/// The app must not get that press.
pub(crate) fn route_serial(
    event: SeatSerial,
    last: &mut Option<u32>,
    frame: Option<(&mut Decorations, Option<Viewport>)>,
) -> Option<ToplevelCall> {
    if let Some(serial) = event.press() {
        *last = Some(serial);
    }
    let (decorations, viewport) = frame?;
    if !matches!(event, SeatSerial::Press { .. }) {
        decorations.seat_event(event);
        return None;
    }
    decorations.press_on_edge(event, viewport)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pressed {
    Button(u32),
    Touch(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeldPress {
    serial: u32,
    pressed: Pressed,
}

/// A press past this limit drops the oldest.
pub(crate) const MAX_HELD_PRESSES: usize = 8;

/// Oldest first.
#[derive(Clone, Copy, Debug, Default)]
struct HeldPresses {
    presses: [Option<HeldPress>; MAX_HELD_PRESSES],
    len: usize,
}

impl HeldPresses {
    /// Adds `press`, and replaces an older one of the same button or touch.
    fn hold(&mut self, press: HeldPress) {
        self.let_go(|held| held.pressed == press.pressed);
        if self.len == MAX_HELD_PRESSES {
            self.presses.rotate_left(1);
            self.len -= 1;
        }
        self.presses[self.len] = Some(press);
        self.len += 1;
    }

    /// Removes the presses for which `ended` is true.
    fn let_go(&mut self, ended: impl Fn(&HeldPress) -> bool) {
        let mut kept = 0;
        for i in 0..self.len {
            let press = self.presses[i].take();
            if let Some(press) = press.filter(|press| !ended(press)) {
                self.presses[kept] = Some(press);
                kept += 1;
            }
        }
        self.len = kept;
    }

    fn holds_button(&self) -> bool {
        let mut held = self.presses[..self.len].iter().flatten();
        held.any(|press| matches!(press.pressed, Pressed::Button(_)))
    }

    /// The serial of the newest press for which `picks` is true.
    fn newest_serial(&self, picks: impl Fn(Pressed) -> bool) -> Option<u32> {
        let mut held = self.presses[..self.len].iter().rev().flatten();
        held.find(|press| picks(press.pressed))
            .map(|press| press.serial)
    }
}

/// An edge or corner of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResizeEdge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl ResizeEdge {
    /// The value of `xdg_toplevel.resize_edge`.
    pub(crate) const fn protocol_value(self) -> u32 {
        match self {
            ResizeEdge::Top => 1,
            ResizeEdge::Bottom => 2,
            ResizeEdge::Left => 4,
            ResizeEdge::TopLeft => 5,
            ResizeEdge::BottomLeft => 6,
            ResizeEdge::Right => 8,
            ResizeEdge::TopRight => 9,
            ResizeEdge::BottomRight => 10,
        }
    }

    /// The value of `wp_cursor_shape_device_v1.shape`.
    pub(crate) const fn cursor_shape(self) -> u32 {
        match self {
            ResizeEdge::Right => 18,
            ResizeEdge::Top => 19,
            ResizeEdge::TopRight => 20,
            ResizeEdge::TopLeft => 21,
            ResizeEdge::Bottom => 22,
            ResizeEdge::BottomRight => 23,
            ResizeEdge::BottomLeft => 24,
            ResizeEdge::Left => 25,
        }
    }

    /// `None` for no side and for two opposite ones.
    const fn of(top: bool, bottom: bool, left: bool, right: bool) -> Option<ResizeEdge> {
        Some(match (top, bottom, left, right) {
            (true, false, false, false) => ResizeEdge::Top,
            (false, true, false, false) => ResizeEdge::Bottom,
            (false, false, true, false) => ResizeEdge::Left,
            (false, false, false, true) => ResizeEdge::Right,
            (true, false, true, false) => ResizeEdge::TopLeft,
            (true, false, false, true) => ResizeEdge::TopRight,
            (false, true, true, false) => ResizeEdge::BottomLeft,
            (false, true, false, true) => ResizeEdge::BottomRight,
            _ => return None,
        })
    }
}

/// What the app asks of its window. Positions are in surface units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WindowAction {
    Move,
    Resize(ResizeEdge),
    Minimize,
    ToggleMaximize,
    /// The compositor's window menu at a position.
    WindowMenu {
        x: f32,
        y: f32,
    },
    Close,
}

impl From<CoreEdge> for ResizeEdge {
    fn from(edge: CoreEdge) -> ResizeEdge {
        match edge {
            CoreEdge::Top => ResizeEdge::Top,
            CoreEdge::Bottom => ResizeEdge::Bottom,
            CoreEdge::Left => ResizeEdge::Left,
            CoreEdge::Right => ResizeEdge::Right,
            CoreEdge::TopLeft => ResizeEdge::TopLeft,
            CoreEdge::TopRight => ResizeEdge::TopRight,
            CoreEdge::BottomLeft => ResizeEdge::BottomLeft,
            CoreEdge::BottomRight => ResizeEdge::BottomRight,
        }
    }
}

impl From<WindowRequest> for WindowAction {
    fn from(request: WindowRequest) -> WindowAction {
        match request {
            WindowRequest::Move => WindowAction::Move,
            WindowRequest::Resize { edge } => WindowAction::Resize(edge.into()),
            WindowRequest::Minimize => WindowAction::Minimize,
            WindowRequest::ToggleMaximize => WindowAction::ToggleMaximize,
            WindowRequest::ShowWindowMenu { x_dp, y_dp } => {
                WindowAction::WindowMenu { x: x_dp, y: y_dp }
            }
            WindowRequest::Close => WindowAction::Close,
        }
    }
}

/// A request to the `xdg_toplevel`, or the close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToplevelCall {
    Move {
        serial: u32,
    },
    Resize {
        serial: u32,
        edge: ResizeEdge,
    },
    SetMinimized,
    SetMaximized,
    UnsetMaximized,
    WindowMenu {
        serial: u32,
        x: i32,
        y: i32,
    },
    /// Handled by the host like the compositor's `close`.
    Close,
}

/// The state of the window's frame.
#[derive(Debug)]
pub(crate) struct Decorations {
    /// Whether the compositor offers `zxdg_decoration_manager_v1`.
    offered: bool,
    /// Set by the current configure sequence.
    pending: FrameState,
    /// Set by the last finished one.
    applied: FrameState,
    /// Whether a configure sequence has ended yet.
    told: bool,
    presses: HeldPresses,
    /// In surface units, while the pointer is over the window.
    pointer: Option<(f64, f64)>,
}

impl Decorations {
    /// Until the first configure the app draws the frame, so the window always has controls.
    pub(crate) fn new(offered: bool) -> Decorations {
        Decorations {
            offered,
            pending: FrameState::default(),
            applied: FrameState::default(),
            told: false,
            presses: HeldPresses::default(),
            pointer: None,
        }
    }

    /// Handles the decoration's `configure`.
    pub(crate) fn mode_answered(&mut self, mode: u32) {
        self.pending.server_side = self.offered && mode == MODE_SERVER_SIDE;
    }

    pub(crate) fn states_configured(&mut self, states: &[u8]) {
        self.pending.states = WindowStates::of(states);
    }

    pub(crate) fn capabilities_sent(&mut self, capabilities: &[u8]) {
        self.pending.capabilities = Capabilities::of(capabilities);
    }

    /// Applies what the configure sequence set. True the first time and when who draws the frame
    /// changed, which is then to be logged ([`Decorations::mode_line`]).
    pub(crate) fn apply(&mut self) -> bool {
        let before = self.applied.server_side;
        self.applied = self.pending;
        let first = !std::mem::replace(&mut self.told, true);
        first || before != self.applied.server_side
    }

    /// The log line that says who draws the frame.
    pub(crate) fn mode_line(&self) -> &'static str {
        if self.draws_own_frame() {
            "decorations=client"
        } else {
            "decorations=server"
        }
    }

    pub(crate) fn draws_own_frame(&self) -> bool {
        !self.applied.server_side
    }

    /// The height of the header bar in physical pixels. 0 if the compositor draws the frame, in
    /// full screen, and for an invalid `scale`.
    pub(crate) fn top_inset_px(&self, scale: f32) -> i32 {
        let shown = self.draws_own_frame() && !self.applied.states.fullscreen;
        if !shown || !scale.is_finite() || scale <= 0.0 {
            return 0;
        }
        // Fits: at most 47 dp at the largest scale.
        (HEADER_BAR_HEIGHT_DP * scale).round() as i32
    }

    /// Sets the top inset. True if it changed and a frame is needed.
    pub(crate) fn set_inset(&self, core: &mut HostCore) -> bool {
        core.insets(0, self.top_inset_px(core.density()), 0, 0)
    }

    /// The window's state for the app's header bar.
    pub(crate) fn window_frame(&self, buttons: ButtonLayout) -> WindowFrame {
        let FrameState {
            states,
            capabilities,
            ..
        } = self.applied;
        let mut frame = WindowFrame::default();
        frame.app_draws_frame = self.draws_own_frame();
        frame.maximized = states.maximized;
        frame.fullscreen = states.fullscreen;
        frame.activated = states.activated;
        frame.tiled =
            states.tiled_left || states.tiled_right || states.tiled_top || states.tiled_bottom;
        frame.can_show_menu = capabilities.window_menu;
        frame.can_maximize = capabilities.maximize;
        frame.can_minimize = capabilities.minimize;
        frame.buttons = buttons;
        frame
    }

    /// The toplevel request for the app's `request`. The window menu also accepts the seat's `last`
    /// press, because a secondary click asks for it at the release. A move or a resize needs a
    /// press that is still held.
    pub(crate) fn call_for_request(
        &self,
        request: WindowRequest,
        last: Option<u32>,
    ) -> Option<ToplevelCall> {
        let action = WindowAction::from(request);
        self.call_for(action).or_else(|| match action {
            WindowAction::WindowMenu { x, y }
                if self.applied.capabilities.window_menu && x.is_finite() && y.is_finite() =>
            {
                Some(ToplevelCall::WindowMenu {
                    serial: last?,
                    x: x.round() as i32,
                    y: y.round() as i32,
                })
            }
            _ => None,
        })
    }

    /// Updates the held presses.
    pub(crate) fn seat_event(&mut self, event: SeatSerial) {
        match event {
            SeatSerial::Press { serial, button } => self.presses.hold(HeldPress {
                serial,
                pressed: Pressed::Button(button),
            }),
            SeatSerial::TouchDown { serial, id } => self.presses.hold(HeldPress {
                serial,
                pressed: Pressed::Touch(id),
            }),
            SeatSerial::Release { button } => {
                self.presses
                    .let_go(|held| held.pressed == Pressed::Button(button));
            }
            SeatSerial::TouchUp { id } => {
                self.presses
                    .let_go(|held| held.pressed == Pressed::Touch(id));
            }
            SeatSerial::TouchCancel => {
                self.presses
                    .let_go(|held| matches!(held.pressed, Pressed::Touch(_)));
            }
            // The window is not told about buttons released elsewhere.
            SeatSerial::Enter | SeatSerial::Leave => {
                self.presses
                    .let_go(|held| matches!(held.pressed, Pressed::Button(_)));
            }
            // A key cannot start a move, a resize or the menu.
            SeatSerial::Key { .. } => {}
        }
    }

    /// Ends the presses of a device the seat no longer has.
    pub(crate) fn devices(&mut self, offered: Devices) {
        if !offered.pointer {
            self.seat_event(SeatSerial::Leave);
            self.pointer = None;
        }
        if !offered.touch {
            self.seat_event(SeatSerial::TouchCancel);
        }
    }

    /// In surface units, or `None` when the pointer is not over the window.
    pub(crate) fn pointer_at(&mut self, at: Option<(f64, f64)>) {
        self.pointer = at;
    }

    /// The toplevel request for `action`. `None` if it needs a press and none is held, if the
    /// compositor does not support it, or if the window's state does not allow it.
    pub(crate) fn call_for(&self, action: WindowAction) -> Option<ToplevelCall> {
        let FrameState {
            states,
            capabilities,
            ..
        } = self.applied;
        // The primary button or a touch can drag. Any button can open the menu.
        let drag = self.presses.newest_serial(|pressed| {
            matches!(pressed, Pressed::Button(BTN_LEFT) | Pressed::Touch(_))
        });
        let any = self.presses.newest_serial(|_| true);
        Some(match action {
            WindowAction::Move if !states.fullscreen => ToplevelCall::Move { serial: drag? },
            WindowAction::Resize(edge) if !states.fullscreen && !states.maximized => {
                ToplevelCall::Resize {
                    serial: drag?,
                    edge,
                }
            }
            WindowAction::Minimize if capabilities.minimize => ToplevelCall::SetMinimized,
            WindowAction::ToggleMaximize if capabilities.maximize => {
                if states.maximized {
                    ToplevelCall::UnsetMaximized
                } else {
                    ToplevelCall::SetMaximized
                }
            }
            WindowAction::WindowMenu { x, y } if capabilities.window_menu => {
                if !x.is_finite() || !y.is_finite() {
                    return None;
                }
                ToplevelCall::WindowMenu {
                    serial: any?,
                    // The cast saturates, and the compositor clamps the position.
                    x: x.round() as i32,
                    y: y.round() as i32,
                }
            }
            WindowAction::Close => ToplevelCall::Close,
            _ => return None,
        })
    }

    /// The resize edge under the pointer, if the app draws the frame. `None` while a button is
    /// held, because a drag that reaches the border belongs to the app. Tiled and constrained sides
    /// do not resize.
    pub(crate) fn edge(&self, viewport: Option<Viewport>) -> Option<ResizeEdge> {
        let states = self.applied.states;
        if !self.draws_own_frame() || states.maximized || states.fullscreen {
            return None;
        }
        if self.presses.holds_button() {
            return None;
        }
        let viewport = viewport?;
        let (x, y) = self.pointer?;
        let scale = f64::from(viewport.scale);
        let width = f64::from(viewport.width_px) / scale;
        let height = f64::from(viewport.height_px) / scale;
        if !((0.0..width).contains(&x) && (0.0..height).contains(&y)) {
            return None;
        }
        let near = |from_start: f64, length: f64, reach: f64| {
            (from_start < reach, length - from_start <= reach)
        };
        let (left, right) = near(x, width, RESIZE_BORDER_DP);
        let (top, bottom) = near(y, height, RESIZE_BORDER_DP);
        // A corner reaches along both of its edges.
        let (corner_left, corner_right) = near(x, width, RESIZE_CORNER_DP);
        let (corner_top, corner_bottom) = near(y, height, RESIZE_CORNER_DP);
        let vertical = left || right;
        let horizontal = top || bottom;
        let (top, bottom) = (
            top || (vertical && corner_top),
            bottom || (vertical && corner_bottom),
        );
        let (left, right) = (
            left || (horizontal && corner_left),
            right || (horizontal && corner_right),
        );
        ResizeEdge::of(
            top && !states.tiled_top && !states.constrained_top,
            bottom && !states.tiled_bottom && !states.constrained_bottom,
            left && !states.tiled_left && !states.constrained_left,
            right && !states.tiled_right && !states.constrained_right,
        )
    }

    /// The change needed to show the resize cursor over an edge, or the app's cursor elsewhere.
    /// Call it after every pointer event and every configure, which can move an edge under a
    /// resting pointer.
    pub(crate) fn edge_cursor<W: SurfaceWindow>(
        &self,
        driver: &mut Driver<W, LinuxInput>,
    ) -> Option<CursorChange> {
        let shape = self.edge(driver.viewport()).map(ResizeEdge::cursor_shape);
        driver.hold_cursor(shape)
    }

    /// Holds `press`. Returns the resize to start if it is the primary button's on a resize edge.
    pub(crate) fn press_on_edge(
        &mut self,
        press: SeatSerial,
        viewport: Option<Viewport>,
    ) -> Option<ToplevelCall> {
        // Before the press is held, because a held button hides the edges.
        let edge = self.edge(viewport);
        self.seat_event(press);
        let SeatSerial::Press {
            button: BTN_LEFT, ..
        } = press
        else {
            return None;
        };
        self.call_for(WindowAction::Resize(edge?))
    }
}

#[cfg(test)]
mod tests;
