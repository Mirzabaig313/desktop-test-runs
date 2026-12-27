//! What the app asks of its window on a desktop where it draws its own frame: the
//! [`WindowRequest`]s its header bar queues ([`BuildCx::window_drag_area`],
//! [`BuildCx::window_button`]) and the host pulls ([`App::take_window_requests`]), and the
//! window's state the host tells the app ([`WindowFrame`], [`Env::window_frame`]).
//!
//! [`BuildCx::window_drag_area`]: crate::BuildCx::window_drag_area
//! [`BuildCx::window_button`]: crate::BuildCx::window_button
//! [`App::take_window_requests`]: crate::App::take_window_requests
//! [`Env::window_frame`]: crate::Env::window_frame

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::reactive::extension;

/// The most window requests kept between two pulls of the host. At the bound the oldest is
/// dropped: a host that pulls after every call into the app holds at most a few.
pub const MAX_WINDOW_REQUESTS: usize = 16;

/// A request of the app to its window, which a desktop host carries out: on Linux without
/// server-side decorations through the `xdg_toplevel`. A request that needs the user's press (a
/// move, a resize, the window menu) is carried out only while that press is held, and one the
/// window manager does not offer is dropped.
///
/// Exhaustive on purpose, as the other host-facing enums are: a new request fails to compile in
/// each host that pulls them until it handles it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowRequest {
    /// The window manager moves the window with the pointer: a drag of the header bar.
    Move,
    /// The window manager resizes the window from `edge` with the pointer.
    Resize {
        /// The edge or corner that moves.
        edge: ResizeEdge,
    },
    /// Minimise the window.
    Minimize,
    /// Maximise the window, or restore it when it is maximised.
    ToggleMaximize,
    /// The window manager's window menu, at a point of the window in dp.
    ShowWindowMenu {
        /// From the window's left edge.
        x_dp: f32,
        /// From the window's top edge.
        y_dp: f32,
    },
    /// Close the window, as the window manager's close does.
    Close,
}

/// An edge or corner of a window that a resize drags. Exhaustive, since a host matches it inside
/// [`WindowRequest::Resize`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResizeEdge {
    /// The top edge.
    Top,
    /// The bottom edge.
    Bottom,
    /// The left edge.
    Left,
    /// The right edge.
    Right,
    /// The top-left corner.
    TopLeft,
    /// The top-right corner.
    TopRight,
    /// The bottom-left corner.
    BottomLeft,
    /// The bottom-right corner.
    BottomRight,
}

/// The requests queued since the host's last pull, oldest first, in a ring that never grows.
#[derive(Default)]
pub(crate) struct WindowQueue {
    slots: RefCell<[Option<WindowRequest>; MAX_WINDOW_REQUESTS]>,
    start: Cell<usize>,
    len: Cell<usize>,
}

impl WindowQueue {
    /// Queues `request`, the oldest dropped at the bound.
    pub(crate) fn push(&self, request: WindowRequest) {
        let (mut start, mut len) = (self.start.get(), self.len.get());
        if len == MAX_WINDOW_REQUESTS {
            start = (start + 1) % MAX_WINDOW_REQUESTS;
            len -= 1;
        }
        self.slots.borrow_mut()[(start + len) % MAX_WINDOW_REQUESTS] = Some(request);
        self.start.set(start);
        self.len.set(len + 1);
    }

    /// The requests queued, oldest first, and an empty queue. An empty queue gives an empty
    /// `Vec`, which touches no heap.
    pub(crate) fn take(&self) -> Vec<WindowRequest> {
        let (start, len) = (self.start.get(), self.len.get());
        if len == 0 {
            return Vec::new();
        }
        let mut slots = self.slots.borrow_mut();
        let taken = (0..len)
            .filter_map(|i| slots[(start + i) % MAX_WINDOW_REQUESTS].take())
            .collect();
        self.start.set(0);
        self.len.set(0);
        taken
    }
}

/// The current app's queue. Inside the runtime.
pub(crate) fn window_queue() -> Rc<WindowQueue> {
    extension::<WindowQueue>()
}

/// The most buttons on each side of a [`ButtonLayout`].
pub const MAX_SIDE_BUTTONS: usize = 3;

/// A button of a window's own frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WindowButton {
    /// Minimises the window.
    Minimize,
    /// Maximises the window, or restores a maximised one.
    Maximize,
    /// Closes the window.
    Close,
}

/// Which buttons a window's own frame shows at its start and at its end, in order, as the
/// desktop sets them: GNOME's `button-layout` ([`ButtonLayout::parse`]). [`ButtonLayout::CLOSE_ONLY`]
/// at start, GNOME's default (`appmenu:close`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ButtonLayout {
    /// The buttons at the bar's start, in order.
    pub start: [Option<WindowButton>; MAX_SIDE_BUTTONS],
    /// The buttons at the bar's end, in order.
    pub end: [Option<WindowButton>; MAX_SIDE_BUTTONS],
}

impl ButtonLayout {
    /// A close button at the end, nothing else.
    pub const CLOSE_ONLY: ButtonLayout = ButtonLayout {
        start: [None; MAX_SIDE_BUTTONS],
        end: [Some(WindowButton::Close), None, None],
    };

    /// The layout of a GNOME `button-layout` value such as `appmenu:minimize,maximize,close`:
    /// the names before the colon at the start, those after it at the end (with no colon, all at
    /// the start). Names other than `minimize`, `maximize` and `close`, a button named twice, and
    /// a fourth button of a side count for nothing.
    pub fn parse(value: &str) -> ButtonLayout {
        let (start, end) = value.split_once(':').unwrap_or((value, ""));
        let mut layout = ButtonLayout {
            start: [None; MAX_SIDE_BUTTONS],
            end: [None; MAX_SIDE_BUTTONS],
        };
        let mut seen = [false; 3];
        for (names, side) in [(start, &mut layout.start), (end, &mut layout.end)] {
            let mut n = 0;
            for name in names.split(',') {
                let (button, index) = match name.trim() {
                    "minimize" => (WindowButton::Minimize, 0),
                    "maximize" => (WindowButton::Maximize, 1),
                    "close" => (WindowButton::Close, 2),
                    _ => continue,
                };
                if seen[index] || n == MAX_SIDE_BUTTONS {
                    continue;
                }
                seen[index] = true;
                side[n] = Some(button);
                n += 1;
            }
        }
        layout
    }
}

impl Default for ButtonLayout {
    fn default() -> ButtonLayout {
        ButtonLayout::CLOSE_ONLY
    }
}

/// The app's window as a desktop host tells it, for a header bar the app draws
/// ([`Env::window_frame`](crate::Env::window_frame)). [`WindowFrame::default`] at start, which no
/// phone host changes: the app draws no frame. A host changes the fields of a default value and
/// sets it with `HostCore::window_frame`, which writes it only when it changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct WindowFrame {
    /// The app draws the window's frame (its header bar), false at start: the window manager
    /// draws none.
    pub app_draws_frame: bool,
    /// The window is maximised: its maximise button restores it.
    pub maximized: bool,
    /// The window fills the screen: no header bar shows.
    pub fullscreen: bool,
    /// The window has the keyboard, true at start: a header bar shows its backdrop look otherwise.
    pub activated: bool,
    /// The window is tiled on a side of the screen.
    pub tiled: bool,
    /// The window manager offers its window menu, true at start.
    pub can_show_menu: bool,
    /// The window manager maximises the window, true at start.
    pub can_maximize: bool,
    /// The window manager minimises the window, true at start.
    pub can_minimize: bool,
    /// The buttons of the frame and their places.
    pub buttons: ButtonLayout,
}

impl Default for WindowFrame {
    fn default() -> WindowFrame {
        WindowFrame {
            app_draws_frame: false,
            maximized: false,
            fullscreen: false,
            activated: true,
            tiled: false,
            can_show_menu: true,
            can_maximize: true,
            can_minimize: true,
            buttons: ButtonLayout::CLOSE_ONLY,
        }
    }
}

impl WindowFrame {
    /// Whether the frame shows `button`: the window manager offers what it does (close always).
    pub fn offers(&self, button: WindowButton) -> bool {
        match button {
            WindowButton::Minimize => self.can_minimize,
            WindowButton::Maximize => self.can_maximize,
            WindowButton::Close => true,
        }
    }
}
