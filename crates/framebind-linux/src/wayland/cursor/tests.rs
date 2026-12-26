//! The cursor: its shapes, and when one is set.

use super::*;

fn change(serial: u32, shape: u32) -> Option<CursorChange> {
    Some(CursorChange { serial, shape })
}

#[test]
fn each_cursor_has_its_protocol_shape() {
    for (cursor, shape) in [
        (Cursor::Default, 1),
        (Cursor::Pointer, 4),
        (Cursor::Text, 9),
        (Cursor::NotAllowed, 15),
        (Cursor::ResizeHorizontal, 26),
        (Cursor::ResizeVertical, 27),
    ] {
        assert_eq!(shape_of(cursor), Some(shape), "{cursor:?}");
    }
}

#[test]
fn a_shape_is_set_once_per_enter() {
    let mut cursor = CursorState::default();
    assert_eq!(
        cursor.change_to(Some(SHAPE_TEXT)),
        None,
        "not in the window"
    );
    cursor.entered(7);
    assert_eq!(cursor.change_to(Some(SHAPE_TEXT)), change(7, SHAPE_TEXT));
    assert_eq!(cursor.change_to(Some(SHAPE_TEXT)), None, "it shows");
    assert_eq!(
        cursor.change_to(Some(SHAPE_DEFAULT)),
        change(7, SHAPE_DEFAULT)
    );
    cursor.entered(9);
    assert_eq!(
        cursor.change_to(Some(SHAPE_DEFAULT)),
        change(9, SHAPE_DEFAULT),
        "an enter leaves the cursor undefined"
    );
}

#[test]
fn the_serial_goes_with_the_pointer() {
    let mut cursor = CursorState::default();
    cursor.entered(7);
    cursor.left();
    assert_eq!(cursor.change_to(Some(SHAPE_TEXT)), None);
}

#[test]
fn an_unknown_cursor_code_keeps_the_last_cursor() {
    let mut cursor = CursorState::default();
    cursor.entered(7);
    assert_eq!(
        cursor.change_to(None),
        change(7, SHAPE_DEFAULT),
        "the arrow after an enter"
    );
    cursor.change_to(Some(SHAPE_TEXT));
    assert_eq!(cursor.change_to(None), None, "the text beam stays");
}

#[test]
fn a_held_shape_shows_over_the_apps() {
    let mut cursor = CursorState::default();
    cursor.entered(3);
    assert_eq!(cursor.change_to(Some(SHAPE_TEXT)), change(3, SHAPE_TEXT));
    cursor.hold(Some(25));
    assert_eq!(cursor.change_to(Some(SHAPE_TEXT)), change(3, 25));
    assert_eq!(
        cursor.change_to(Some(SHAPE_POINTER)),
        None,
        "the held shape shows"
    );
    cursor.hold(None);
    assert_eq!(
        cursor.change_to(Some(SHAPE_POINTER)),
        change(3, SHAPE_POINTER)
    );
}

#[test]
fn a_leave_lets_go_of_the_held_shape() {
    let mut cursor = CursorState::default();
    cursor.entered(3);
    cursor.hold(Some(25));
    cursor.left();
    cursor.entered(4);
    assert_eq!(cursor.change_to(Some(SHAPE_TEXT)), change(4, SHAPE_TEXT));
}
