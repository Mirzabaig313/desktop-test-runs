//! What the machine tests do as a user would: real input through `SendInput`, which goes to the
//! window in front.

use std::mem::size_of;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_MOVE, MOUSEEVENTF_WHEEL,
    MOUSEINPUT, SendInput, SetFocus, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CURSORINFO, GetCursorInfo, GetForegroundWindow, GetWindowThreadProcessId,
    HWND_NOTOPMOST, HWND_TOPMOST, LoadCursorW, SWP_NOMOVE, SWP_NOSIZE, SetCursorPos,
    SetForegroundWindow, SetWindowPos,
};
use windows::core::PCWSTR;

/// Brings `hwnd`, a window of this thread, to the front with the keyboard's focus, and puts the
/// cursor on `at`, on the screen. Windows lets a process take the front only on its rules
/// (`SetForegroundWindow`): here it is the last to get input, from a move of the mouse over the
/// window raised above all others, and its thread shares the input state of the window in front
/// (`AttachThreadInput`) while it asks.
pub(crate) fn front_with_cursor_at(hwnd: HWND, at: POINT) {
    let keep = SWP_NOMOVE | SWP_NOSIZE;
    // SAFETY: each call takes numbers and handles of live windows; a refusal leaves the test to
    // fail on its own check of the window in front.
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, keep);
        let _ = SetCursorPos(at.x, at.y);
        let _ = nudge();
        let front = GetForegroundWindow();
        let front_thread = if front.is_invalid() {
            0
        } else {
            GetWindowThreadProcessId(front, None)
        };
        let own = GetCurrentThreadId();
        let attached = front_thread != 0
            && front_thread != own
            && AttachThreadInput(own, front_thread, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        if attached {
            let _ = AttachThreadInput(own, front_thread, false);
        }
        let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, keep);
    }
}

/// The window in front and the one with this thread's keyboard focus.
pub(crate) fn front_and_focus() -> (HWND, HWND) {
    // SAFETY: neither takes anything.
    unsafe { (GetForegroundWindow(), GetFocus()) }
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
        .map(|&(key, up)| {
            let flags = if up {
                KEYEVENTF_KEYUP
            } else {
                KEYBD_EVENT_FLAGS(0)
            };
            keyboard(key, 0, flags)
        })
        .collect();
    send(&inputs)
}

/// `text` as a program types it: each UTF-16 unit pressed and let go, with no key of its own.
pub(crate) fn unicode(text: &str) -> bool {
    let inputs: Vec<INPUT> = text
        .encode_utf16()
        .flat_map(|unit| {
            [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP]
                .map(|flags| keyboard(0, unit, flags))
        })
        .collect();
    send(&inputs)
}

fn keyboard(key: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(key),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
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
