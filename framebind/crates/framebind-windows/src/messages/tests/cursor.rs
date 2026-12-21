//! The cursor message and the system cursors.

use framebind_core::Cursor;

use super::super::cursor::{WM_SETCURSOR, over_client, system_cursor};
use super::words;

/// A `WM_SETCURSOR`'s `lparam`: the hit-test code, and the mouse message that moved it.
fn hit(code: u16) -> isize {
    const WM_MOUSEMOVE: u16 = 0x0200;
    words(code, WM_MOUSEMOVE).cast_signed()
}

#[test]
fn the_client_area_is_the_apps() {
    assert_eq!(over_client(WM_SETCURSOR, hit(1)), Some(true));
}

#[test]
fn the_frame_and_its_edges_are_windows() {
    // The caption, the left edge, the bottom right corner, and nowhere.
    for code in [2, 10, 17, 0] {
        assert_eq!(over_client(WM_SETCURSOR, hit(code)), Some(false), "{code}");
    }
}

#[test]
fn another_message_is_no_cursor_message() {
    assert_eq!(over_client(0x0200, hit(1)), None);
}

#[test]
fn each_cursor_has_its_system_cursor() {
    let pairs = [
        (Cursor::Default, 32512),
        (Cursor::Text, 32513),
        (Cursor::Pointer, 32649),
        (Cursor::ResizeHorizontal, 32644),
        (Cursor::ResizeVertical, 32645),
        (Cursor::NotAllowed, 32648),
    ];
    for (cursor, number) in pairs {
        assert_eq!(system_cursor(cursor), number, "{cursor:?}");
    }
}
