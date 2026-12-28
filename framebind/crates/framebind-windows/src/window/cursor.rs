//! Which cursor the window sets. It sets the app's while the mouse is over the client area, and
//! only when it changes. Windows sets its own at the frame's edges.

use framebind_core::Cursor;

use crate::messages::pointer::{PT_MOUSE, PointerInput, PointerMessage, PointerStep};

#[derive(Clone, Copy, Debug)]
pub(crate) struct CursorPlace {
    /// What the client asked for last.
    asked: Cursor,
    /// `None` when Windows' own may show.
    shown: Option<Cursor>,
    /// The mouse is over the client area.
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

    /// Records the cursor the client wants, and returns it if it has to be set now.
    pub(crate) fn asked(&mut self, cursor: Cursor) -> Option<Cursor> {
        self.asked = cursor;
        if !self.inside || self.shown == Some(cursor) {
            return None;
        }
        self.shown = Some(cursor);
        Some(cursor)
    }

    /// Handles `WM_SETCURSOR` and returns the cursor to set.
    pub(crate) fn set_cursor_message(&mut self, over_client: bool) -> Option<Cursor> {
        self.inside = over_client;
        self.shown = over_client.then_some(self.asked);
        self.shown
    }

    /// Follows the mouse in and out of the client area. Called before the client gets the message.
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
