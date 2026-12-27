//! The app's own window: its title, by which a toast names the app, and its way to the front for a
//! tap.

use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_text::unwind::drop_panic_payload;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetClassNameW, GetWindow, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
};
use windows::core::BOOL;

/// Room for a class's name with its NUL: a class has at most 256 characters (`WNDCLASSEXW`,
/// Microsoft's page).
const MAX_CLASS_UNITS: usize = 257;

/// Room for a title with its NUL. The host's titles have at most 50 characters.
const MAX_TITLE_UNITS: usize = 257;

/// The classes of a console's window, which Windows reports as the program's own: the console's,
/// and the one that stands for it under another terminal.
const CONSOLE_CLASSES: [&str; 2] = ["ConsoleWindowClass", "PseudoConsoleWindow"];

/// The title of the app's window; `None` for no window and for an empty title.
///
/// The window's own thread is asked for it, so this waits while that is busy. The host gives its
/// window one title, words of the app's own.
pub(super) fn app_title() -> Option<String> {
    let window = app_window()?;
    let mut title = [0_u16; MAX_TITLE_UNITS];
    // SAFETY: the call takes any window handle and fails for one that is gone. `title` is this
    // frame's, which waits for the answer, and the title is cut to it.
    let len = unsafe { GetWindowTextW(window, &mut title) };
    let title = title.get(..usize::try_from(len).ok()?)?;
    let title = String::from_utf16(title).ok()?;
    (!title.is_empty()).then_some(title)
}

/// Restores the app's window when it is minimised, and asks Windows to bring it to the front.
/// Windows decides: it lets a program do so for a tap of the user's, and else the button on the
/// taskbar flashes. An app whose window is not there yet opens it by itself.
pub(super) fn raise() {
    let Some(window) = app_window() else { return };
    // SAFETY: each call takes any window handle and fails for one that is gone. What each says is
    // Windows' decision, which nothing here goes against.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(window);
    }
}

/// The first top-level window that is the app's own.
fn app_window() -> Option<HWND> {
    let mut found: Option<HWND> = None;
    // SAFETY: `look_at` is called on this thread before the call returns, with the address of
    // `found`, which lives past it and which nothing else uses meanwhile.
    let result = unsafe { EnumWindows(Some(look_at), LPARAM((&raw mut found) as isize)) };
    // An error too when `look_at` ended the search, so only `found` counts.
    drop(result);
    found
}

/// `EnumWindows`' callback: ends the search at the app's window and puts it in `found`.
///
/// # Safety
///
/// `found` is the address of an `Option<HWND>` that this call alone uses (`app_window`).
unsafe extern "system" fn look_at(window: HWND, found: LPARAM) -> BOOL {
    let is_app_window = catch_unwind(AssertUnwindSafe(|| is_app_window(window)));
    let is_app_window = is_app_window.unwrap_or_else(|payload| {
        drop_panic_payload(payload);
        false
    });
    if is_app_window {
        // SAFETY: the caller's duty.
        unsafe { *(found.0 as *mut Option<HWND>) = Some(window) };
    }
    BOOL::from(!is_app_window)
}

/// Whether this process made `window`, and it is visible, belongs to no other window and is no
/// console's.
fn is_app_window(window: HWND) -> bool {
    let mut process = 0;
    let mut class = [0_u16; MAX_CLASS_UNITS];
    // SAFETY: each call takes any window handle and fails for one that is gone. `process` and
    // `class` are this frame's, and the class's name is cut to it.
    let (is_visible, has_owner, class_len) = unsafe {
        GetWindowThreadProcessId(window, Some(&raw mut process));
        (
            IsWindowVisible(window).as_bool(),
            GetWindow(window, GW_OWNER).is_ok(),
            GetClassNameW(window, &mut class),
        )
    };
    let class_len = usize::try_from(class_len).unwrap_or_default();
    let class = class.get(..class_len).unwrap_or_default();
    let is_console = CONSOLE_CLASSES
        .iter()
        .any(|console| class.iter().copied().eq(console.encode_utf16()));
    process == std::process::id() && is_visible && !has_owner && !is_console
}
