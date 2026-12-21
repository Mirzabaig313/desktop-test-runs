//! What the machine tests do as a user would: real input through `SendInput`, which goes to the
//! window in front.

use std::mem::size_of;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    MOUSE_EVENT_FLAGS, MOUSEEVENTF_MOVE, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSORINFO, GetCursorInfo, LoadCursorW, SetCursorPos, SetForegroundWindow,
};
use windows::core::PCWSTR;

/// Brings `hwnd` to the front and puts the cursor on `at`, on the screen.
pub(crate) fn front_with_cursor_at(hwnd: HWND, at: POINT) {
    // SAFETY: both take numbers; a refusal leaves the test to fail on what follows.
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        let _ = SetCursorPos(at.x, at.y);
    }
}

fn send(inputs: &[INPUT]) -> bool {
    // SAFETY: the records are whole and the size is theirs.
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, data: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy: 0,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// One wheel notch away from the user (`delta` 120).
pub(crate) fn wheel(delta: i32) -> bool {
    send(&[mouse(MOUSEEVENTF_WHEEL, 0, delta.cast_unsigned())])
}

/// A move of one pixel to the right and back.
pub(crate) fn nudge() -> bool {
    send(&[
        mouse(MOUSEEVENTF_MOVE, 1, 0),
        mouse(MOUSEEVENTF_MOVE, -1, 0),
    ])
}

/// The keys, each pressed (`false`) or let go (`true`), in order.
pub(crate) fn keys(strokes: &[(u16, bool)]) -> bool {
    let inputs: Vec<INPUT> = strokes
        .iter()
        .map(|&(key, up)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(key),
                    wScan: 0,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
        .collect();
    send(&inputs)
}

/// Whether the cursor on the screen is Windows' own of the number `system_cursor`.
pub(crate) fn cursor_shows(system_cursor: u16) -> bool {
    let mut info = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    let name = PCWSTR(std::ptr::without_provenance(usize::from(system_cursor)));
    // SAFETY: `info` is sized and outlives the call; the cursor is one of Windows' own.
    unsafe {
        GetCursorInfo(&mut info).is_ok()
            && LoadCursorW(None, name).is_ok_and(|cursor| cursor == info.hCursor)
    }
}
