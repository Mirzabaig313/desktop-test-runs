//! The cursor message (`WM_SETCURSOR`): Windows asks the window under the pointer which cursor
//! shows, and the system cursors the app's [`Cursor`] names.

use framebind_core::Cursor;

use super::low_word;

pub(crate) const WM_SETCURSOR: u32 = 0x0020;

/// `WM_SETCURSOR`'s hit-test code for the client area.
const HTCLIENT: u16 = 1;

/// The system cursors, as `LoadCursorW` takes their numbers (`IDC_*`).
const IDC_ARROW: u16 = 32512;
const IDC_IBEAM: u16 = 32513;
const IDC_SIZEWE: u16 = 32644;
const IDC_SIZENS: u16 = 32645;
const IDC_NO: u16 = 32648;
const IDC_HAND: u16 = 32649;

/// Decodes a cursor message: whether the pointer is over the client area, where the app's cursor
/// shows. `None` for any other message. Over the frame Windows shows its own (the resize
/// arrows), so the message goes to it.
pub(crate) fn over_client(msg: u32, lparam: isize) -> Option<bool> {
    (msg == WM_SETCURSOR).then(|| low_word(lparam.cast_unsigned()) == HTCLIENT)
}

/// The number of the system cursor that shows `cursor`; the arrow for one Windows has no
/// cursor for.
pub(crate) fn system_cursor(cursor: Cursor) -> u16 {
    match cursor {
        Cursor::Text => IDC_IBEAM,
        Cursor::Pointer => IDC_HAND,
        Cursor::ResizeHorizontal => IDC_SIZEWE,
        Cursor::ResizeVertical => IDC_SIZENS,
        Cursor::NotAllowed => IDC_NO,
        _ => IDC_ARROW,
    }
}
