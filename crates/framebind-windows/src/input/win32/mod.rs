//! What Windows is asked about the input, on Windows: the mouse as a pointer, a pointer's
//! samples, the modifiers held, a key's own character, the wheel's setting and the system cursor.
//! Each call sends the window nothing.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use framebind_core::Modifiers;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, MAPVK_VK_TO_CHAR, MapVirtualKeyExW, VK_CONTROL, VK_LWIN,
    VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Input::Pointer::{
    EnableMouseInPointer, GetPointerInfo, GetPointerInfoHistory, POINTER_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessagePos, LoadCursorW, SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetCursor, SystemParametersInfoW,
};
use windows::core::PCWSTR;

use super::pointer::MAX_POINTER_SAMPLES;
use crate::event_loop::waits::counter_frequency;
use crate::keys::{base_character, modifiers};
use crate::messages::ScreenPoint;
use crate::messages::pointer::counter_ns;
use crate::window::input::{PointerReading, Readings};

/// The lines a notch scrolls where Windows does not say: its own default.
const DEFAULT_WHEEL_UNITS: u32 = 3;

/// Whether the mouse sends pointer messages: [`take_mouse_as_pointer`] was taken.
static MOUSE_IS_POINTER: AtomicBool = AtomicBool::new(false);

/// Makes the mouse send pointer messages (`WM_POINTER*`) as the pen and touch do, for the rest
/// of the process. False when Windows refuses: the mouse then sends its old messages, which the
/// window leaves to Windows. Called once, before the first window.
pub(crate) fn take_mouse_as_pointer() -> bool {
    // SAFETY: it takes a flag; a second call is refused and changes nothing.
    let taken = unsafe { EnableMouseInPointer(true) }.is_ok();
    if taken {
        MOUSE_IS_POINTER.store(true, Ordering::Relaxed);
    }
    taken
}

/// Whether [`take_mouse_as_pointer`] was taken in this process.
pub(crate) fn mouse_is_pointer() -> bool {
    MOUSE_IS_POINTER.load(Ordering::Relaxed)
}

/// Where the cursor was when Windows queued the message being handled.
pub(crate) fn message_position() -> ScreenPoint {
    // SAFETY: it reads one number of this thread's queue.
    let packed = unsafe { GetMessagePos() };
    // Two signed 16-bit halves, as `GET_X_LPARAM` and `GET_Y_LPARAM` read them.
    ScreenPoint {
        x_px: i32::from((packed & 0xFFFF) as u16 as i16),
        y_px: i32::from((packed >> 16) as u16 as i16),
    }
}

/// The samples of pointer `id`'s message into `into`, oldest first: its history (at most
/// [`MAX_POINTER_SAMPLES`], the newest) when `history`, else the newest. Nothing when Windows
/// refuses the id.
pub(crate) fn pointer_readings(id: u16, history: bool, into: &mut Readings) {
    let mut newest = POINTER_INFO::default();
    // SAFETY: `newest` takes one record; an id Windows does not know is refused.
    if unsafe { GetPointerInfo(u32::from(id), &mut newest) }.is_err() {
        return;
    }
    if !history || newest.historyCount <= 1 {
        into.push(reading_of(&newest));
        return;
    }
    let mut entries = [POINTER_INFO::default(); MAX_POINTER_SAMPLES];
    // Within `u32`: the room is 16.
    let mut count = (newest.historyCount as usize).min(entries.len()) as u32;
    // SAFETY: Windows writes at most `count` records, which `entries` has room for; they are the
    // newest, newest first.
    let read =
        unsafe { GetPointerInfoHistory(u32::from(id), &mut count, Some(entries.as_mut_ptr())) };
    if read.is_err() {
        into.push(reading_of(&newest));
        return;
    }
    let count = (count as usize).min(entries.len());
    for entry in entries[..count].iter().rev() {
        into.push(reading_of(entry));
    }
}

fn reading_of(info: &POINTER_INFO) -> PointerReading {
    PointerReading {
        pointer_type: info.pointerType.0,
        flags: info.pointerFlags.0,
        at: ScreenPoint {
            x_px: info.ptPixelLocation.x,
            y_px: info.ptPixelLocation.y,
        },
        input_data: info.InputData,
        time_ns: counter_ns(info.PerformanceCount, counter_frequency()),
    }
}

/// The top left of `hwnd`'s client area on the screen; `None` when Windows refuses.
pub(crate) fn client_origin(hwnd: HWND) -> Option<ScreenPoint> {
    let mut corner = POINT::default();
    // SAFETY: `corner` takes the two numbers; a window that is gone is refused.
    let placed = unsafe { ClientToScreen(hwnd, &mut corner) }.as_bool();
    placed.then_some(ScreenPoint {
        x_px: corner.x,
        y_px: corner.y,
    })
}

/// The modifiers held for the message being handled.
pub(crate) fn modifiers_held() -> Modifiers {
    let state = |key: u16| {
        // SAFETY: it reads one key's state from this thread's message queue.
        unsafe { GetKeyState(i32::from(key)) }
    };
    modifiers([
        state(VK_SHIFT.0),
        state(VK_CONTROL.0),
        state(VK_MENU.0),
        state(VK_LWIN.0),
        state(VK_RWIN.0),
    ])
}

/// The character `virtual_key` types with nothing held, under this thread's keyboard layout.
pub(crate) fn key_character(virtual_key: u16) -> Option<char> {
    // SAFETY: both read one number; a key the layout has no character for answers 0.
    let mapped = unsafe {
        let layout = GetKeyboardLayout(0);
        MapVirtualKeyExW(u32::from(virtual_key), MAPVK_VK_TO_CHAR, Some(layout))
    };
    base_character(mapped)
}

/// The lines a wheel's notch scrolls, or the characters for a horizontal one.
pub(crate) fn wheel_units(horizontal: bool) -> u32 {
    let action = if horizontal {
        SPI_GETWHEELSCROLLCHARS
    } else {
        SPI_GETWHEELSCROLLLINES
    };
    let mut units = DEFAULT_WHEEL_UNITS;
    // SAFETY: both settings write one `u32`, which `units` is, and it outlives the call.
    let read = unsafe {
        SystemParametersInfoW(
            action,
            0,
            Some((&raw mut units).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if read.is_err() {
        return DEFAULT_WHEEL_UNITS;
    }
    units
}

/// Shows the system cursor of that number (`messages::cursor::system_cursor`).
pub(crate) fn show_cursor(system_cursor: u16) {
    let name = PCWSTR(std::ptr::without_provenance(usize::from(system_cursor)));
    // SAFETY: the name is the number of a cursor of Windows' own (`MAKEINTRESOURCE`), which
    // Windows shares and never frees, and an unknown number is refused. `SetCursor` sends nothing.
    unsafe {
        if let Ok(cursor) = LoadCursorW(None, name) {
            SetCursor(Some(cursor));
        }
    }
}

#[cfg(test)]
pub(crate) mod user;
