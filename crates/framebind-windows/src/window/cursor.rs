//! Where the mouse is for the cursor, and which cursor the window last set: the cursor the app
//! asks for shows while the mouse is over the client area, set again only when it differs from
//! the one set last. `WM_SETCURSOR` sets it over the client area too, so it shows on the first
//! entry and the frame's edges keep Windows' own.

use framebind_core::Cursor;

use crate::messages::pointer::{PT_MOUSE, PointerInput, PointerMessage, PointerStep};

/// What the window knows of the mouse and the cursor.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CursorPlace {
    /// The cursor the client asked for last.
    asked: Cursor,
    /// The cursor the window set last; `None` when Windows' own may show.
    shown: Option<Cursor>,
    /// Whether the mouse is over the client area.
    inside: bool,
    /// Windows' id of the mouse.
    mouse: Option<u16>,
}

impl CursorPlace {
    pub(crate) const fn new() -> CursorPlace {
        CursorPlace {
            asked: Cursor::Default,
            shown: None,
            inside: false,
            mouse: None,
        }
    }

    /// The cursor the client asks for after a call; the cursor to set now, if any.
    pub(crate) fn asked(&mut self, cursor: Cursor) -> Option<Cursor> {
        self.asked = cursor;
        if !self.inside || self.shown == Some(cursor) {
            return None;
        }
        self.shown = Some(cursor);
        Some(cursor)
    }

    /// `WM_SETCURSOR`: over the client area the app's cursor is set, elsewhere Windows sets its
    /// own. The cursor to set, if any.
    pub(crate) fn set_cursor_message(&mut self, over_client: bool) -> Option<Cursor> {
        self.inside = over_client;
        self.shown = over_client.then_some(self.asked);
        self.shown
    }

    /// A pointer message, before the client is told: the mouse's moves say whether it is over the
    /// client area, and its leave that it is not. Another pointer's say nothing.
    pub(crate) fn pointer(&mut self, message: &PointerMessage, newest: Option<&PointerInput>) {
        if newest.is_some_and(|sample| sample.pointer_type == PT_MOUSE) {
            self.mouse = Some(message.id);
        }
        if self.mouse != Some(message.id) {
            return;
        }
        match (message.step, newest) {
            (PointerStep::Leave, _) => {
                self.inside = false;
                self.shown = None;
            }
            (PointerStep::Hover | PointerStep::Move, Some(sample)) => {
                self.inside = sample.is_in_client();
            }
            _ => {}
        }
    }
}
