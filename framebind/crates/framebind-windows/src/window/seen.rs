//! What the window procedure saw, for the machine tests: messages that no client is told of, and
//! the message that carried a wheel. Built for tests only.

use std::cell::Cell;

use crate::messages::cursor::{WM_SETCURSOR, over_client};

/// Windows enters a menu's modal loop.
const WM_ENTERMENULOOP: u32 = 0x0211;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_POINTERWHEEL: u32 = 0x024E;

thread_local! {
    static CURSOR_OVER_CLIENT: Cell<u32> = const { Cell::new(0) };
    static MENU_LOOPS: Cell<u32> = const { Cell::new(0) };
    static LAST_WHEEL: Cell<u32> = const { Cell::new(0) };
}

/// Notes one message of a window of this thread.
pub(crate) fn note(msg: u32, lparam: isize) {
    if msg == WM_SETCURSOR && over_client(msg, lparam) == Some(true) {
        CURSOR_OVER_CLIENT.set(CURSOR_OVER_CLIENT.get() + 1);
    }
    if msg == WM_ENTERMENULOOP {
        MENU_LOOPS.set(MENU_LOOPS.get() + 1);
    }
    if matches!(msg, WM_MOUSEWHEEL | WM_POINTERWHEEL) {
        LAST_WHEEL.set(msg);
    }
}

/// How many `WM_SETCURSOR` over the client area came on this thread.
#[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "read by the Windows machine tests")
)]
pub(crate) fn cursor_messages() -> u32 {
    CURSOR_OVER_CLIENT.get()
}

/// How many menu loops began on this thread.
#[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "read by the Windows machine tests")
)]
pub(crate) fn menu_loops() -> u32 {
    MENU_LOOPS.get()
}

/// The last wheel message's number, 0 for none.
#[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "read by the Windows machine tests")
)]
pub(crate) fn last_wheel() -> u32 {
    LAST_WHEEL.get()
}
