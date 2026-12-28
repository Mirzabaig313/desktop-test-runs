//! The window of an app that draws its own frame on a desktop: the [`WindowRequest`]s its header
//! bar queues for the host, and the [`WindowFrame`] the host reports.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::reactive::extension;

/// The most window requests kept until the host takes them. Past it, the oldest is dropped.
pub const MAX_WINDOW_REQUESTS: usize = 16;

/// What the app asks of its window. A move, a resize and the window menu work only while the user's
/// press is held. A request that the window manager does not support is dropped.
///
/// Exhaustive, because a host must handle every request.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowRequest {
    /// Move the window with the pointer.
    Move,
    /// Resize the window with the pointer.
    Resize {
        /// The edge or corner that moves.
        edge: ResizeEdge,
    },
    /// Minimise the window.
    Minimize,
    /// Maximise the window, or restore a maximised one.
    ToggleMaximize,
    /// Show the window manager's menu at a point of the window.
    ShowWindowMenu {
        /// Distance from the window's left edge in dp.
        x_dp: f32,
        /// Distance from the window's top edge in dp.
        y_dp: f32,
    },
    /// Close the window.
    Close,
}

/// The edge or corner that a resize drags.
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

/// A ring of the requests the host has not taken.
#[derive(Default)]
pub(crate) struct WindowQueue {
    slots: RefCell<[Option<WindowRequest>; MAX_WINDOW_REQUESTS]>,
    start: Cell<usize>,
    len: Cell<usize>,
}

impl WindowQueue {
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

    /// Empties the queue, oldest first. An empty queue does not allocate.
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

/// Must run inside the runtime.
pub(crate) fn window_queue() -> Rc<WindowQueue> {
    extension::<WindowQueue>()
}

/// The most buttons on each side of a [`ButtonLayout`].
pub const MAX_SIDE_BUTTONS: usize = 3;

/// A button of a window's frame.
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

/// The buttons at the start and the end of a window's frame, as the desktop's settings order them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ButtonLayout {
    /// The buttons at the start, in order.
    pub start: [Option<WindowButton>; MAX_SIDE_BUTTONS],
    /// The buttons at the end, in order.
    pub end: [Option<WindowButton>; MAX_SIDE_BUTTONS],
}

impl ButtonLayout {
    /// A close button at the end, GNOME's default.
    pub const CLOSE_ONLY: ButtonLayout = ButtonLayout {
        start: [None; MAX_SIDE_BUTTONS],
        end: [Some(WindowButton::Close), None, None],
    };

    /// Parses a GNOME `button-layout` value such as `appmenu:minimize,maximize,close`. The names
    /// before the colon go to the start, the others to the end. Without a colon all go to the
    /// start. Unknown names, repeated buttons and a fourth button on a side are ignored.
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

/// The state of the app's window on a desktop, for a header bar the app draws
/// ([`Env::window_frame`](crate::Env::window_frame)). A phone's host leaves it at the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct WindowFrame {
    /// The window manager draws no frame, so the app draws its header bar. False at start.
    pub app_draws_frame: bool,
    /// The window is maximised.
    pub maximized: bool,
    /// The window fills the screen and shows no header bar.
    pub fullscreen: bool,
    /// The window has the keyboard. True at start.
    pub activated: bool,
    /// The window is tiled to a side of the screen.
    pub tiled: bool,
    /// The window manager has a window menu. True at start.
    pub can_show_menu: bool,
    /// The window manager can maximise the window. True at start.
    pub can_maximize: bool,
    /// The window manager can minimise the window. True at start.
    pub can_minimize: bool,
    /// The buttons and their places.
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
    /// Whether the window manager supports `button`. Always true for close.
    pub fn offers(&self, button: WindowButton) -> bool {
        match button {
            WindowButton::Minimize => self.can_minimize,
            WindowButton::Maximize => self.can_maximize,
            WindowButton::Close => true,
        }
    }
}
