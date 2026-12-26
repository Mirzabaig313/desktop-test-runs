//! Pointer messages, the table of pressed pointers, and where each sample goes.

use framebind_host::host::{
    ACTION_DOWN, ACTION_MOVE, ACTION_POINTER_DOWN, ACTION_UP, PointerSample, TOOL_TYPE_FINGER,
    TOOL_TYPE_MOUSE, TOOL_TYPE_STYLUS,
};

use super::super::ScreenPoint;
use super::super::buttons::OtherButtons;
use super::super::pointer::*;
use super::{position, words};

const IN_RANGE: u16 = 0x0002;
const IN_CONTACT: u16 = 0x0004;
const FIRST_BUTTON: u16 = 0x0010;
const SECOND_BUTTON: u16 = 0x0020;
const PRIMARY: u16 = 0x2000;
const CANCELED: u16 = 0x8000;
/// The flags of a pressed pointer: in range, in contact, its first button down.
const PRESSED: u16 = IN_RANGE | IN_CONTACT | FIRST_BUTTON;

/// The decoded message `msg` of pointer `id` with `flags`.
fn message(msg: u32, id: u16, flags: u16) -> PointerMessage {
    pointer(msg, words(id, flags), position(10, 20)).expect("a pointer message")
}

/// A sample of `pointer_type` at (3, 4) in a client area of 100 by 80.
fn input(pointer_type: i32) -> PointerInput {
    PointerInput {
        pointer_type,
        x_px: 3.0,
        y_px: 4.0,
        client_px: (100.0, 80.0),
        time_ns: 50,
    }
}

/// The same sample at (`x_px`, `y_px`).
fn input_at(pointer_type: i32, (x_px, y_px): (f32, f32)) -> PointerInput {
    PointerInput {
        x_px,
        y_px,
        ..input(pointer_type)
    }
}

fn down(table: &mut PointerTable, id: u16, pointer_type: i32) -> PointerRoute {
    table.route(message(WM_POINTERDOWN, id, PRESSED), input(pointer_type))
}

/// A press whose route the test does not look at.
fn press(table: &mut PointerTable, id: u16, pointer_type: i32) {
    let _ = down(table, id, pointer_type);
}

/// The first touch of a session: the primary one.
fn primary_down(table: &mut PointerTable, id: u16) -> PointerRoute {
    let first = message(WM_POINTERDOWN, id, PRESSED | PRIMARY);
    table.route(first, input(PT_TOUCH))
}

/// The sample a route hands to the app's touch path.
fn touch(route: PointerRoute) -> PointerSample {
    match route.press {
        PressCall::Touch(sample) => sample,
        other => panic!("not a touch: {other:?}"),
    }
}

/// The pointer whose press alone a route cancels, and when.
fn cancelled(route: PointerRoute) -> (i32, i64) {
    match route.press {
        PressCall::Cancel { pointer, time_ns } => (pointer, time_ns),
        other => panic!("not a cancel: {other:?}"),
    }
}

/// Where and when a route hovers.
fn hovered(route: PointerRoute) -> (f32, f32, i64) {
    match route.hover {
        HoverCall::At {
            x_px,
            y_px,
            time_ns,
        } => (x_px, y_px, time_ns),
        other => panic!("not a hover: {other:?}"),
    }
}

fn ends_hover(route: PointerRoute) -> bool {
    matches!(route.hover, HoverCall::End)
}

/// Whether a route makes no call at all.
fn is_nothing(route: PointerRoute) -> bool {
    matches!(route.press, PressCall::Nothing) && matches!(route.hover, HoverCall::Nothing)
}

#[test]
fn a_pointer_message_decodes_its_id_and_position() {
    let decoded = pointer(WM_POINTERDOWN, words(7, PRESSED), position(640, 480));
    assert_eq!(
        decoded,
        Some(PointerMessage {
            id: 7,
            step: PointerStep::Down,
            at: Some(ScreenPoint {
                x_px: 640,
                y_px: 480
            }),
            first_button: true,
            primary: false,
            other_buttons: OtherButtons::NONE,
        })
    );
    assert!(message(WM_POINTERDOWN, 7, PRESSED | PRIMARY).primary);
}

#[test]
fn a_position_left_of_the_screen_is_negative() {
    let decoded = pointer(WM_POINTERUPDATE, words(1, IN_RANGE), position(-5, i16::MIN));
    let at = decoded.and_then(|message| message.at);
    assert_eq!(
        at,
        Some(ScreenPoint {
            x_px: -5,
            y_px: -32_768
        })
    );
}

#[test]
fn contact_tells_a_move_from_a_hover() {
    let step = |flags| message(WM_POINTERUPDATE, 1, flags).step;
    assert_eq!(step(PRESSED), PointerStep::Move);
    assert_eq!(step(IN_RANGE), PointerStep::Hover);
}

#[test]
fn a_cancelled_pointer_is_a_cancel() {
    for msg in [WM_POINTERDOWN, WM_POINTERUPDATE, WM_POINTERUP] {
        assert_eq!(message(msg, 1, CANCELED).step, PointerStep::Cancel);
    }
}

#[test]
fn a_capture_change_has_no_position() {
    // Its lparam is a window handle, not a position.
    let decoded = message(WM_POINTERCAPTURECHANGED, 1, 0);
    assert_eq!((decoded.step, decoded.at), (PointerStep::Cancel, None));
}

#[test]
fn another_message_is_no_pointer_message() {
    for msg in [0, WM_POINTERUPDATE - 1, 0x0200, u32::MAX] {
        assert_eq!(pointer(msg, words(1, PRESSED), position(1, 1)), None);
    }
}

#[test]
fn a_pointer_id_above_31_is_dropped() {
    let mut table = PointerTable::new();
    for id in 0..32_u16 {
        let sample = touch(down(&mut table, id, PT_TOUCH));
        assert_eq!(sample.pointer, i32::from(id));
    }
    // The next pointer's id would be 32.
    assert!(is_nothing(down(&mut table, 32, PT_TOUCH)));
    let moved = table.route(message(WM_POINTERUPDATE, 32, PRESSED), input(PT_TOUCH));
    assert!(is_nothing(moved));
}

#[test]
fn a_large_windows_id_takes_a_low_id() {
    let mut table = PointerTable::new();
    assert_eq!(touch(down(&mut table, 4_000, PT_TOUCH)).pointer, 0);
    assert_eq!(touch(down(&mut table, u16::MAX, PT_TOUCH)).pointer, 1);
}

#[test]
fn a_lifted_pointer_frees_its_id() {
    let mut table = PointerTable::new();
    press(&mut table, 900, PT_TOUCH);
    let up = table.route(message(WM_POINTERUP, 900, IN_RANGE), input(PT_TOUCH));
    let up = touch(up);
    assert_eq!((up.action, up.pointer), (ACTION_UP, 0));
    assert_eq!(touch(down(&mut table, 901, PT_TOUCH)).pointer, 0);
}

#[test]
fn only_the_first_press_starts_a_gesture() {
    let mut table = PointerTable::new();
    assert_eq!(touch(down(&mut table, 5, PT_TOUCH)).action, ACTION_DOWN);
    assert_eq!(
        touch(down(&mut table, 6, PT_TOUCH)).action,
        ACTION_POINTER_DOWN
    );
    // Its Up was lost: the same pointer presses again, under the id it has.
    let again = touch(down(&mut table, 6, PT_TOUCH));
    assert_eq!((again.action, again.pointer), (ACTION_POINTER_DOWN, 1));
}

#[test]
fn a_press_carries_its_kind_to_the_end() {
    let kinds = [
        (PT_TOUCH, TOOL_TYPE_FINGER),
        (PT_PEN, TOOL_TYPE_STYLUS),
        (PT_MOUSE, TOOL_TYPE_MOUSE),
    ];
    for (pointer_type, tool_type) in kinds {
        let mut table = PointerTable::new();
        let pressed = touch(down(&mut table, 1, pointer_type));
        assert_eq!(pressed.tool_type, tool_type);
        assert_eq!((pressed.x, pressed.y, pressed.time_ns), (3.0, 4.0, 50));
        let moved = table.route(message(WM_POINTERUPDATE, 1, PRESSED), input(pointer_type));
        assert_eq!(touch(moved).action, ACTION_MOVE);
        // The pointer may be gone when the Up is read, so its type is unknown.
        let up = touch(table.route(message(WM_POINTERUP, 1, 0), input(0)));
        assert_eq!((up.action, up.tool_type), (ACTION_UP, tool_type));
    }
}

#[test]
fn an_up_without_a_down_does_nothing() {
    let mut table = PointerTable::new();
    for msg in [WM_POINTERUP, WM_POINTERCAPTURECHANGED] {
        let route = table.route(message(msg, 1, 0), input(PT_MOUSE));
        assert!(is_nothing(route));
    }
}

#[test]
fn an_unknown_pointer_type_is_refused() {
    for pointer_type in [i32::MIN, -1, 0, 1, 5, 6, i32::MAX] {
        let mut table = PointerTable::new();
        assert!(is_nothing(down(&mut table, 1, pointer_type)));
        let hover = message(WM_POINTERUPDATE, 1, IN_RANGE);
        assert!(is_nothing(table.route(hover, input(pointer_type))));
    }
}

#[test]
fn a_secondary_mouse_press_is_no_touch() {
    let mut table = PointerTable::new();
    let right = message(WM_POINTERDOWN, 1, IN_RANGE | IN_CONTACT | SECOND_BUTTON);
    assert!(is_nothing(table.route(right, input(PT_MOUSE))));
    let lifted = table.route(message(WM_POINTERUP, 1, IN_RANGE), input(PT_MOUSE));
    assert!(is_nothing(lifted));
}

#[test]
fn losing_the_primary_button_ends_the_press() {
    let mut table = PointerTable::new();
    press(&mut table, 1, PT_MOUSE);
    let right_stays = message(WM_POINTERUPDATE, 1, IN_RANGE | IN_CONTACT | SECOND_BUTTON);
    let route = table.route(right_stays, input(PT_MOUSE));
    assert_eq!(touch(route).action, ACTION_UP);
}

#[test]
fn a_hover_after_a_lost_up_ends_it() {
    let mut table = PointerTable::new();
    press(&mut table, 1, PT_PEN);
    let hover = message(WM_POINTERUPDATE, 1, IN_RANGE);
    assert_eq!(
        touch(table.route(hover, input(PT_PEN))).action,
        ACTION_UP,
        "the press ends"
    );
    let next = table.route(hover, input(PT_PEN));
    assert!(matches!(next.press, PressCall::Nothing));
    assert_eq!(hovered(next), (3.0, 4.0, 50));
}

#[test]
fn a_touch_never_hovers() {
    let mut table = PointerTable::new();
    let hover = message(WM_POINTERUPDATE, 1, IN_RANGE);
    assert!(is_nothing(table.route(hover, input(PT_TOUCH))));
    assert_eq!(hovered(table.route(hover, input(PT_MOUSE))), (3.0, 4.0, 50));
}

#[test]
fn a_leave_ends_the_hover_unless_pressed() {
    let mut table = PointerTable::new();
    let leave = message(WM_POINTERLEAVE, 1, 0);
    assert!(ends_hover(table.route(leave, input(PT_MOUSE))));
    // A pressed mouse is dragged out of the window, and its Up comes from there.
    press(&mut table, 1, PT_MOUSE);
    assert!(is_nothing(table.route(leave, input(PT_MOUSE))));
    let up = table.route(message(WM_POINTERUP, 1, 0), input(PT_MOUSE));
    assert_eq!(touch(up).action, ACTION_UP);
}

#[test]
fn a_leave_cancels_a_pressed_touch_or_pen() {
    for (pointer_type, hover_ends) in [(PT_TOUCH, false), (PT_PEN, true)] {
        let mut table = PointerTable::new();
        press(&mut table, 1, pointer_type);
        // The pointer is gone, and its type with it.
        let left = table.route(message(WM_POINTERLEAVE, 1, 0), input(0));
        assert_eq!(cancelled(left), (0, 50));
        assert_eq!(ends_hover(left), hover_ends);
        let next = touch(down(&mut table, 2, pointer_type));
        assert_eq!((next.action, next.pointer), (ACTION_DOWN, 0));
    }
}

#[test]
fn a_primary_touch_ends_lost_ones() {
    let mut table = PointerTable::new();
    press(&mut table, 1, PT_TOUCH);
    press(&mut table, 2, PT_TOUCH);
    // Both lifts were lost: a primary touch is the first one down.
    let first = touch(primary_down(&mut table, 3));
    assert_eq!((first.action, first.pointer), (ACTION_DOWN, 0));
    for id in [1, 2] {
        let late = table.route(message(WM_POINTERUP, id, 0), input(PT_TOUCH));
        assert!(is_nothing(late), "touch {id} is forgotten");
    }
    let second = touch(down(&mut table, 4, PT_TOUCH));
    assert_eq!(second.action, ACTION_POINTER_DOWN);
}

#[test]
fn a_primary_touch_leaves_a_held_mouse() {
    let mut table = PointerTable::new();
    press(&mut table, 1, PT_MOUSE);
    let first = touch(primary_down(&mut table, 2));
    assert_eq!((first.action, first.pointer), (ACTION_POINTER_DOWN, 1));
    // A mouse is always the primary pointer of its kind: it ends no touch.
    let up = table.route(message(WM_POINTERUP, 1, 0), input(PT_MOUSE));
    assert_eq!(touch(up).action, ACTION_UP);
    let again = message(WM_POINTERDOWN, 1, PRESSED | PRIMARY);
    let again = touch(table.route(again, input(PT_MOUSE)));
    assert_eq!(again.action, ACTION_POINTER_DOWN);
}

#[test]
fn a_cancel_ends_one_press_once() {
    for (msg, flags) in [(WM_POINTERCAPTURECHANGED, 0), (WM_POINTERUPDATE, CANCELED)] {
        let mut table = PointerTable::new();
        press(&mut table, 1, PT_TOUCH);
        press(&mut table, 2, PT_TOUCH);
        let lost = message(msg, 2, flags);
        assert_eq!(cancelled(table.route(lost, input(0))), (1, 50));
        assert!(is_nothing(table.route(lost, input(0))));
        // The other touch goes on.
        let moved = message(WM_POINTERUPDATE, 1, PRESSED);
        let moved = touch(table.route(moved, input(PT_TOUCH)));
        assert_eq!((moved.action, moved.pointer), (ACTION_MOVE, 0));
    }
}

#[test]
fn a_cancelled_mouse_hovers_nothing() {
    // It may be outside the window, where no further leave comes.
    let mut table = PointerTable::new();
    press(&mut table, 1, PT_MOUSE);
    let lost = table.route(message(WM_POINTERCAPTURECHANGED, 1, 0), input(0));
    assert_eq!(cancelled(lost), (0, 50));
    assert!(ends_hover(lost));
}

#[test]
fn a_released_mouse_hovers_where_it_is() {
    let release = |msg, flags, at| {
        let mut table = PointerTable::new();
        press(&mut table, 1, PT_MOUSE);
        let route = table.route(message(msg, 1, flags), input_at(PT_MOUSE, at));
        assert_eq!(touch(route).action, ACTION_UP);
        route
    };
    // The Up, a move with the first button up, and a move with none down.
    let releases = [
        (WM_POINTERUP, IN_RANGE),
        (WM_POINTERUPDATE, IN_RANGE | IN_CONTACT | SECOND_BUTTON),
        (WM_POINTERUPDATE, IN_RANGE),
    ];
    for (msg, flags) in releases {
        for at in [(0.0, 0.0), (99.0, 79.0)] {
            assert_eq!(hovered(release(msg, flags, at)), (at.0, at.1, 50));
        }
        for at in [(-1.0, 4.0), (3.0, -1.0), (100.0, 4.0), (3.0, 80.0)] {
            assert!(ends_hover(release(msg, flags, at)), "{at:?} is outside");
        }
    }
}

#[test]
fn a_touch_ends_the_hover() {
    let mut table = PointerTable::new();
    assert!(ends_hover(down(&mut table, 1, PT_TOUCH)));
    assert!(ends_hover(down(&mut table, 2, PT_TOUCH)));
    let up = table.route(message(WM_POINTERUP, 1, 0), input(PT_TOUCH));
    assert!(
        matches!(up.hover, HoverCall::Nothing),
        "a finger hovers nothing"
    );
    // A pressed mouse keeps what it hovers.
    let mouse = down(&mut table, 3, PT_MOUSE);
    assert!(matches!(mouse.hover, HoverCall::Nothing));
}

#[test]
fn clearing_the_table_forgets_every_press() {
    let mut table = PointerTable::new();
    press(&mut table, 1, PT_TOUCH);
    table.clear();
    let up = table.route(message(WM_POINTERUP, 1, 0), input(PT_TOUCH));
    assert!(is_nothing(up));
}

#[test]
fn the_performance_counter_becomes_nanoseconds() {
    assert_eq!(counter_ns(30_000_000, 10_000_000), 3_000_000_000);
    // A count whose product with 10^9 does not fit in 64 bits.
    assert_eq!(counter_ns(1 << 40, 10_000_000), 109_951_162_777_600);
    assert_eq!(counter_ns(5, 0), 0, "no clock is no time");
    assert_eq!(counter_ns(u64::MAX, 1), 0, "past an i64 is no time");
}

#[test]
fn a_mouse_with_another_button_down_hovers() {
    let mut table = PointerTable::new();
    let right_drag = message(WM_POINTERUPDATE, 1, IN_RANGE | IN_CONTACT | SECOND_BUTTON);
    let route = table.route(right_drag, input(PT_MOUSE));
    assert!(matches!(route.press, PressCall::Nothing));
    assert_eq!(hovered(route), (3.0, 4.0, 50));
    assert!(!table.is_pressed());
}

#[test]
fn a_first_button_pressed_after_another_presses() {
    let mut table = PointerTable::new();
    let right = message(WM_POINTERDOWN, 1, IN_RANGE | IN_CONTACT | SECOND_BUTTON);
    let _ = table.route(right, input(PT_MOUSE));
    let both = IN_RANGE | IN_CONTACT | FIRST_BUTTON | SECOND_BUTTON;
    let route = table.route(message(WM_POINTERUPDATE, 1, both), input(PT_MOUSE));
    let sample = touch(route);
    assert_eq!((sample.action, sample.pointer), (ACTION_DOWN, 0));
    assert!(table.is_pressed());
}

#[test]
fn the_mouse_keeps_one_id_for_its_buttons() {
    let mut table = PointerTable::new();
    assert_eq!(table.mouse_pointer(9), Some(0), "the lowest free place");
    press(&mut table, 4, PT_TOUCH);
    press(&mut table, 9, PT_MOUSE);
    assert_eq!(table.mouse_pointer(9), Some(1), "its first button's place");
    for id in 10..40 {
        press(&mut table, id, PT_TOUCH);
    }
    assert_eq!(table.mouse_pointer(77), None, "every place taken");
}
