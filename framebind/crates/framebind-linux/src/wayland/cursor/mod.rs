//! Which cursor shape shows over the window.

use framebind_core::Cursor;

/// Values of `wp_cursor_shape_device_v1.shape`.
pub(crate) const SHAPE_DEFAULT: u32 = 1;
pub(crate) const SHAPE_POINTER: u32 = 4;
pub(crate) const SHAPE_TEXT: u32 = 9;
pub(crate) const SHAPE_NOT_ALLOWED: u32 = 15;
pub(crate) const SHAPE_EW_RESIZE: u32 = 26;
pub(crate) const SHAPE_NS_RESIZE: u32 = 27;

/// `None` for a cursor without a shape here.
pub(crate) fn shape_of(cursor: Cursor) -> Option<u32> {
    match cursor {
        Cursor::Default => Some(SHAPE_DEFAULT),
        Cursor::Text => Some(SHAPE_TEXT),
        Cursor::Pointer => Some(SHAPE_POINTER),
        Cursor::ResizeHorizontal => Some(SHAPE_EW_RESIZE),
        Cursor::ResizeVertical => Some(SHAPE_NS_RESIZE),
        Cursor::NotAllowed => Some(SHAPE_NOT_ALLOWED),
        _ => None,
    }
}

/// A `wp_cursor_shape_device_v1.set_shape` request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CursorChange {
    /// The serial of the pointer's enter, which the compositor checks.
    pub(crate) serial: u32,
    pub(crate) shape: u32,
}

#[derive(Default)]
pub(crate) struct CursorState {
    /// The enter's serial, until the pointer leaves.
    serial: Option<u32>,
    /// The shape set since the enter. `None` right after it, when the cursor is undefined.
    shown: Option<u32>,
    /// The shape for a resize edge, which wins over the app's.
    held: Option<u32>,
}

impl CursorState {
    pub(crate) fn entered(&mut self, serial: u32) {
        *self = CursorState {
            serial: Some(serial),
            shown: None,
            held: None,
        };
    }

    pub(crate) fn left(&mut self) {
        *self = CursorState::default();
    }

    /// Shows `shape` instead of the app's, or the app's again with `None`. A leave also ends it.
    /// [`CursorState::change_to`] returns the request to send.
    pub(crate) fn hold(&mut self, shape: Option<u32>) {
        self.held = shape;
    }

    /// The request needed to show `shape`, or the held shape if there is one. `None` if it shows
    /// already or the pointer is elsewhere. Without any shape the last one stays, or the arrow
    /// after an enter.
    pub(crate) fn change_to(&mut self, shape: Option<u32>) -> Option<CursorChange> {
        let serial = self.serial?;
        let shape = self.held.or(shape).or(self.shown).unwrap_or(SHAPE_DEFAULT);
        if self.shown == Some(shape) {
            return None;
        }
        self.shown = Some(shape);
        Some(CursorChange { serial, shape })
    }
}

#[cfg(test)]
mod tests;
