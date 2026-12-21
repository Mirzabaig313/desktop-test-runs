//! The cursor: the shape the app asks for as a shape of `wp_cursor_shape_device_v1`, set again
//! when the pointer enters the window and whenever it changes. Over a resize edge of the window's
//! own frame the host holds the edge's shape, which wins over the app's.

use framebind_core::Cursor;

/// `wp_cursor_shape_device_v1.shape`, the values the host uses.
pub(crate) const SHAPE_DEFAULT: u32 = 1;
pub(crate) const SHAPE_POINTER: u32 = 4;
pub(crate) const SHAPE_TEXT: u32 = 9;
pub(crate) const SHAPE_NOT_ALLOWED: u32 = 15;
pub(crate) const SHAPE_EW_RESIZE: u32 = 26;
pub(crate) const SHAPE_NS_RESIZE: u32 = 27;

/// The shape of `cursor`, or `None` for one this host has no shape for.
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

/// One `wp_cursor_shape_device_v1.set_shape`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CursorChange {
    /// The serial of the pointer's enter, which the compositor checks.
    pub(crate) serial: u32,
    pub(crate) shape: u32,
}

/// What shows over the window while the pointer is in it.
#[derive(Default)]
pub(crate) struct CursorState {
    /// The enter's serial, kept until the pointer leaves.
    serial: Option<u32>,
    /// The shape set since the enter. The cursor is undefined at an enter.
    shown: Option<u32>,
    /// The shape the host holds over the app's, until the pointer leaves or the host lets go.
    held: Option<u32>,
}

impl CursorState {
    /// The pointer entered the window.
    pub(crate) fn entered(&mut self, serial: u32) {
        *self = CursorState {
            serial: Some(serial),
            shown: None,
            held: None,
        };
    }

    /// The pointer left the window, or is gone.
    pub(crate) fn left(&mut self) {
        *self = CursorState::default();
    }

    /// Holds `shape` over the app's shapes, or lets go with `None`. The pointer's leave lets go
    /// too. [`CursorState::change_to`] then tells what to set.
    pub(crate) fn hold(&mut self, shape: Option<u32>) {
        self.held = shape;
    }

    /// What to set so that `shape` shows, or the held shape while there is one; `None` when it
    /// shows already or the pointer is elsewhere. With no shape the last one stays, or the arrow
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
