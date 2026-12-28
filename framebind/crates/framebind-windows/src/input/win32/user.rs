//! Real input for the machine tests, through `SendInput`. It goes to the foreground window.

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

/// Brings `hwnd`, a window of this thread, to the front with the keyboard focus, and puts the
/// cursor on `at`. Windows restricts `SetForegroundWindow`, so this thread first gets some input
/// and shares the input state of the window that is in front.
pub(crate) fn front_with_cursor_at(hwnd: HWND, at: POINT) {
    let keep = SWP_NOMOVE | SWP_NOSIZE;
    // SAFETY: every call takes numbers and handles of live windows. After a refusal the test fails
    // on its own check of the foreground window.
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

/// The foreground window, and the window with this thread's focus.
pub(crate) fn front_and_focus() -> (HWND, HWND) {
    // SAFETY: no arguments.
    unsafe { (GetForegroundWindow(), GetFocus()) }
}

fn send(inputs: &[INPUT]) -> bool {
    // SAFETY: the records are complete and the size is theirs.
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

/// 120 is one notch away from the user.
pub(crate) fn wheel(delta: i32) -> bool {
    send(&[mouse(MOUSEEVENTF_WHEEL, 0, delta.cast_unsigned())])
}

/// Moves the mouse one pixel to the right and back.
pub(crate) fn nudge() -> bool {
    send(&[
        mouse(MOUSEEVENTF_MOVE, 1, 0),
        mouse(MOUSEEVENTF_MOVE, -1, 0),
    ])
}

/// Each key with whether it is released, in order.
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

/// Types `text` as a program does, without keys.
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

/// Whether the system cursor with this number is on the screen.
pub(crate) fn cursor_shows(system_cursor: u16) -> bool {
    let mut info = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    let name = PCWSTR(std::ptr::without_provenance(usize::from(system_cursor)));
    // SAFETY: `info` has its size set and outlives the call. The cursor is one of Windows' own.
    unsafe {
        GetCursorInfo(&mut info).is_ok()
            && LoadCursorW(None, name).is_ok_and(|cursor| cursor == info.hCursor)
    }
}
