//! The window's own frame where the compositor draws none: GNOME's Mutter offers no
//! `zxdg_decoration_manager_v1`, so a window there has no title bar, no buttons and no border
//! unless the client draws them. What this module decides, from plain
//! numbers, so it is tested on any machine:
//!
//! - who draws the frame ([`Decorations::draws_own_frame`]): the compositor when it answered the
//!   host's ask for server-side decorations with them, the app otherwise;
//! - the top inset the app's header bar fills ([`Decorations::top_inset_px`]), set in
//!   `Env::safe_area` through [`Decorations::set_inset`];
//! - the toplevel's states and the compositor's capabilities, which the decoration's mode joins:
//!   all three are double-buffered, applied at the `xdg_surface.configure` that ends their
//!   sequence ([`Decorations::apply`]);
//! - the serial a request of the window takes: that of the newest press of a button or touch
//!   that is still held ([`Decorations::seat_event`]), since the compositor starts a move, a resize or the
//!   window menu only for a user's press;
//! - what a window action becomes on the toplevel ([`Decorations::call_for`]);
//! - the resize edges the host keeps along the window's border while it draws its own frame:
//!   which edge is under the pointer ([`Decorations::edge`]), its cursor, and a press there
//!   ([`Decorations::press_on_edge`]), which the app never sees.
//!
//! Nothing here allocates: every value is a number, and the configure's arrays are read in place.

use framebind_host::driver::Driver;
use framebind_host::host::viewport::Viewport;
use framebind_host::host::{AccessibilitySync, HostCore};
use framebind_host::surface::SurfaceWindow;

use framebind_core::{ButtonLayout, ResizeEdge as CoreEdge, WindowFrame, WindowRequest};

use crate::shell_input::LinuxInput;
use crate::shell_input::seat::SeatEvents;
use crate::wayland::cursor::CursorChange;

use crate::wayland::pointer::BTN_LEFT;
use crate::wayland::seat::Devices;

/// The height of the header bar the app draws in its own frame, and so the top inset, in dp:
/// libadwaita 1.8's `headerbar` `min-height` of 47 px (`src/stylesheet/widgets/_header-bar.scss`,
/// branch `libadwaita-1-8`), the height of an `AdwHeaderBar` in a window's content, where the
/// app draws its bar. The 46 px rule of that file is a header bar set as a GTK window's own
/// title bar (`window:not(.ssd-frame) > .titlebar headerbar`), which this frame is not.
pub(crate) const HEADER_BAR_HEIGHT_DP: f32 = 47.0;

/// The width of the border along each edge where a press resizes the window, in dp, inside the
/// window: the host draws no shadow to hold GTK's 12 px handles outside it, so the border takes
/// from the app's content and is kept narrower than GTK's.
pub(crate) const RESIZE_BORDER_DP: f64 = 6.0;

/// How far a corner's handle reaches along each of its two edges, in dp: GTK's
/// `RESIZE_HANDLE_CORNER_SIZE` of 24 px.
pub(crate) const RESIZE_CORNER_DP: f64 = 24.0;

/// `zxdg_toplevel_decoration_v1.mode`'s `server_side`; any other mode leaves the frame to the
/// app.
pub(crate) const MODE_SERVER_SIDE: u32 = 2;

/// `xdg_toplevel.state`, the values the frame reads.
pub(crate) const STATE_MAXIMIZED: u32 = 1;
pub(crate) const STATE_FULLSCREEN: u32 = 2;
pub(crate) const STATE_ACTIVATED: u32 = 4;
pub(crate) const STATE_TILED_LEFT: u32 = 5;
pub(crate) const STATE_TILED_RIGHT: u32 = 6;
pub(crate) const STATE_TILED_TOP: u32 = 7;
pub(crate) const STATE_TILED_BOTTOM: u32 = 8;
/// Since `xdg_wm_base` version 7: the side does not resize.
pub(crate) const STATE_CONSTRAINED_LEFT: u32 = 10;
pub(crate) const STATE_CONSTRAINED_RIGHT: u32 = 11;
pub(crate) const STATE_CONSTRAINED_TOP: u32 = 12;
pub(crate) const STATE_CONSTRAINED_BOTTOM: u32 = 13;

/// `xdg_toplevel.wm_capabilities`, the values the frame reads.
const CAPABILITY_WINDOW_MENU: u32 = 1;
const CAPABILITY_MAXIMIZE: u32 = 2;
const CAPABILITY_MINIMIZE: u32 = 4;

/// The 32-bit values of a configure's array, in the machine's byte order; bytes past the last
/// whole one count for nothing.
fn values(array: &[u8]) -> impl Iterator<Item = u32> + '_ {
    array
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| u32::from_ne_bytes(*v))
}

/// The states of an `xdg_toplevel.configure` the frame reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WindowStates {
    pub(crate) maximized: bool,
    pub(crate) fullscreen: bool,
    pub(crate) tiled_left: bool,
    pub(crate) tiled_right: bool,
    pub(crate) tiled_top: bool,
    pub(crate) tiled_bottom: bool,
    /// The window has the keyboard's focus: the bar shows its active look, and its backdrop look
    /// otherwise ([`WindowFrame::activated`]).
    pub(crate) activated: bool,
    pub(crate) constrained_left: bool,
    pub(crate) constrained_right: bool,
    pub(crate) constrained_top: bool,
    pub(crate) constrained_bottom: bool,
}

impl WindowStates {
    /// The states in `array`; unknown ones count for nothing.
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

/// What the compositor carries out of the window actions it may not offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Capabilities {
    window_menu: bool,
    maximize: bool,
    minimize: bool,
}

impl Default for Capabilities {
    /// A compositor before `xdg_toplevel` version 5 says nothing: every action is offered.
    fn default() -> Capabilities {
        Capabilities {
            window_menu: true,
            maximize: true,
            minimize: true,
        }
    }
}

impl Capabilities {
    /// The capabilities in `array`: what it does not name is not offered.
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

/// What one configure sequence sets, applied at its end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FrameState {
    /// The compositor answered with server-side decorations.
    server_side: bool,
    states: WindowStates,
    capabilities: Capabilities,
}

/// An event of the seat that carries a serial, or ends the press one belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SeatSerial {
    /// A pointer's button went down; `button` is its evdev code.
    Press {
        serial: u32,
        button: u32,
    },
    /// A pointer's button went up.
    Release {
        button: u32,
    },
    /// The pointer entered the window, or left it: no press of it is held then.
    Enter,
    Leave,
    /// A touch began, or ended.
    TouchDown {
        serial: u32,
        id: i32,
    },
    TouchUp {
        id: i32,
    },
    /// The compositor took every touch.
    TouchCancel,
    /// A key went down: a press of the seat, whose serial no request of the frame takes.
    Key {
        serial: u32,
    },
}

impl SeatSerial {
    /// The serial of a press, a button's, a touch's or a key's; `None` for what ends one.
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

/// Routes one event of the seat that carries a press's serial or ends a press, the one step that
/// keeps the seat's serials (rule 20): a press's serial becomes the seat's `last` press, which a
/// copy names, and the window's own `frame` (its frame state with the window's viewport; `None`
/// when the event is for no window of the process) keeps the presses still held. A press of the
/// primary button on a resize edge comes back as the resize to carry out, and the app is not told
/// of it; every other press is held, and an end lets go of its press.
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

/// What a press is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pressed {
    Button(u32),
    Touch(i32),
}

/// A press still held, with its serial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeldPress {
    serial: u32,
    pressed: Pressed,
}

/// The most presses kept at once: the pointer's buttons and the touches held. A press beyond it
/// drops the oldest, whose serial no request would take.
pub(crate) const MAX_HELD_PRESSES: usize = 8;

/// The presses held, oldest first.
#[derive(Clone, Copy, Debug, Default)]
struct HeldPresses {
    presses: [Option<HeldPress>; MAX_HELD_PRESSES],
    len: usize,
}

impl HeldPresses {
    /// `press` is held, the newest; a press of the same button or touch before it is not.
    fn hold(&mut self, press: HeldPress) {
        self.let_go(|held| held.pressed == press.pressed);
        if self.len == MAX_HELD_PRESSES {
            self.presses.rotate_left(1);
            self.len -= 1;
        }
        self.presses[self.len] = Some(press);
        self.len += 1;
    }

    /// The presses `ended` picks are held no longer; the others keep their order.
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

    /// Whether a pointer's button is held.
    fn holds_button(&self) -> bool {
        let mut held = self.presses[..self.len].iter().flatten();
        held.any(|press| matches!(press.pressed, Pressed::Button(_)))
    }

    /// The serial of the newest press held that `picks` takes.
    fn newest_serial(&self, picks: impl Fn(Pressed) -> bool) -> Option<u32> {
        let mut held = self.presses[..self.len].iter().rev().flatten();
        held.find(|press| picks(press.pressed))
            .map(|press| press.serial)
    }
}

/// An edge or corner of the window a resize drags, as `xdg_toplevel.resize_edge` names them.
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

    /// The `wp_cursor_shape_device_v1.shape` over the edge: the arrow of the side or corner that
    /// moves.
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

    /// The edge of the sides a point is near; `None` for none, or for a pair that is no corner.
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

/// What the app asks of its window, as plain numbers: the host's form of the core's window
/// requests. A position is in the surface's units, which are dp in this host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WindowAction {
    /// A drag of the header bar: the compositor moves the window.
    Move,
    /// A drag of an edge or corner: the compositor resizes the window.
    Resize(ResizeEdge),
    Minimize,
    /// Maximise the window, or restore it when it is maximised (a double click on the bar, or
    /// its maximise button).
    ToggleMaximize,
    /// The compositor's window menu, at a position (a secondary click on the bar).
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

/// One request on the `xdg_toplevel`, or the host's close path.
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
    /// The host's close path, as for the compositor's `close`.
    Close,
}

/// The window's frame (module docs).
#[derive(Debug)]
pub(crate) struct Decorations {
    /// The compositor offers `zxdg_decoration_manager_v1`.
    offered: bool,
    /// What the configure sequence in progress has set.
    pending: FrameState,
    /// What the last finished one set.
    applied: FrameState,
    /// A configure sequence has ended: who draws the frame was told.
    told: bool,
    presses: HeldPresses,
    /// The pointer's position in the surface's units while it is over the window.
    pointer: Option<(f64, f64)>,
}

impl Decorations {
    /// The frame of a window on a compositor that offers the decoration manager or not. Until a
    /// configure says otherwise the app draws the frame, so a window always has its controls.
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

    /// The decoration's `configure`: the mode the compositor chose. Ignored without the manager.
    pub(crate) fn mode_answered(&mut self, mode: u32) {
        self.pending.server_side = self.offered && mode == MODE_SERVER_SIDE;
    }

    /// The `xdg_toplevel.configure`'s states.
    pub(crate) fn states_configured(&mut self, states: &[u8]) {
        self.pending.states = WindowStates::of(states);
    }

    /// The `xdg_toplevel.wm_capabilities` event.
    pub(crate) fn capabilities_sent(&mut self, capabilities: &[u8]) {
        self.pending.capabilities = Capabilities::of(capabilities);
    }

    /// The `xdg_surface.configure` ends the sequence: what it set applies. True at the first one
    /// and when who draws the frame changed: [`Decorations::mode_line`] is due.
    pub(crate) fn apply(&mut self) -> bool {
        let before = self.applied.server_side;
        self.applied = self.pending;
        let first = !std::mem::replace(&mut self.told, true);
        first || before != self.applied.server_side
    }

    /// The fixed line that says who draws the frame, for the log.
    pub(crate) fn mode_line(&self) -> &'static str {
        if self.draws_own_frame() {
            "decorations=client"
        } else {
            "decorations=server"
        }
    }

    /// Whether the app draws the window's frame: no server-side decorations were given.
    pub(crate) fn draws_own_frame(&self) -> bool {
        !self.applied.server_side
    }

    /// The top inset the app's header bar fills, in physical px at `scale` px per dp: the bar's
    /// height while the app draws the frame, except in full screen, where no bar shows, and 0
    /// otherwise or for a scale that is not finite and positive.
    pub(crate) fn top_inset_px(&self, scale: f32) -> i32 {
        let shown = self.draws_own_frame() && !self.applied.states.fullscreen;
        if !shown || !scale.is_finite() || scale <= 0.0 {
            return 0;
        }
        // At most 47 dp at the largest scale: far inside `i32`.
        (HEADER_BAR_HEIGHT_DP * scale).round() as i32
    }

    /// Sets the top inset in `core`'s safe area at its density. True when it changed: then a
    /// frame is owed.
    pub(crate) fn set_inset(&self, core: &mut HostCore) -> bool {
        core.insets(0, self.top_inset_px(core.density()), 0, 0)
    }

    /// The window's state for the app's header bar ([`WindowFrame`]), from what the last
    /// configure sequence set, with the desktop's button layout `buttons`.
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

    /// What the app's `request` becomes on the toplevel ([`Decorations::call_for`]), drained
    /// right after the app call that queued it. The window menu also takes the seat's `last`
    /// press when none is held: a secondary click asks for it at the release, and the
    /// compositor shows the menu for a press already let go, while a move and a resize need one
    /// still held.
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

    /// Keeps the presses held from an event of the seat.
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
            // The pointer's buttons released elsewhere are not told to this window.
            SeatSerial::Enter | SeatSerial::Leave => {
                self.presses
                    .let_go(|held| matches!(held.pressed, Pressed::Button(_)));
            }
            // A move, a resize or the window menu starts only from a button or a touch.
            SeatSerial::Key { .. } => {}
        }
    }

    /// The seat has exactly `offered`: the presses of a device it lost are held no longer.
    pub(crate) fn devices(&mut self, offered: Devices) {
        if !offered.pointer {
            self.seat_event(SeatSerial::Leave);
            self.pointer = None;
        }
        if !offered.touch {
            self.seat_event(SeatSerial::TouchCancel);
        }
    }

    /// The pointer is at `at` in the surface's units, or not over the window.
    pub(crate) fn pointer_at(&mut self, at: Option<(f64, f64)>) {
        self.pointer = at;
    }

    /// What `action` becomes on the toplevel, or `None` when it is dropped: a move, a resize or
    /// the window menu with no press held (the compositor needs one), what the compositor does
    /// not offer, a resize or move of a full-screen window, a resize of a maximised one, and a
    /// menu position that is not finite.
    pub(crate) fn call_for(&self, action: WindowAction) -> Option<ToplevelCall> {
        let FrameState {
            states,
            capabilities,
            ..
        } = self.applied;
        // A drag is the primary button's or a touch's; the menu may come from any button.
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
                    // Saturating: a position off the window is the compositor's to clamp.
                    x: x.round() as i32,
                    y: y.round() as i32,
                }
            }
            WindowAction::Close => ToplevelCall::Close,
            _ => return None,
        })
    }

    /// The resize edge under the pointer of a window of `viewport`'s size, or `None`: not over
    /// one, the compositor draws the frame, the window is maximised or full screen, it has no
    /// size yet, or a button is held, since what a press drags to the border is the app's. A
    /// tiled or constrained side does not resize.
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
        // A corner's handle reaches along both of its edges.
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

    /// What to set so that the cursor shows the resize edge under the pointer, or `driver`'s
    /// app's cursor elsewhere. Asked after every pointer event and every configure: a configure
    /// changes the size and the states the edges follow, with the pointer still.
    pub(crate) fn edge_cursor<W: SurfaceWindow, A: AccessibilitySync>(
        &self,
        driver: &mut Driver<W, LinuxInput, A>,
    ) -> Option<CursorChange> {
        let shape = self.edge(driver.viewport()).map(ResizeEdge::cursor_shape);
        driver.hold_cursor(shape)
    }

    /// A press of the seat while the pointer is where it is: kept as every press is, and when it
    /// is the primary button's on a resize edge, the resize it starts. The caller then hands the
    /// press to no one: the compositor takes the pointer for the resize.
    pub(crate) fn press_on_edge(
        &mut self,
        press: SeatSerial,
        viewport: Option<Viewport>,
    ) -> Option<ToplevelCall> {
        // The edge before the press is held: a held button has none.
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
