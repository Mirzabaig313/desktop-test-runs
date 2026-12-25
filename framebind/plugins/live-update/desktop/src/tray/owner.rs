//! The app's own window, which the icon and the button belong to.

use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_text::unwind::drop_panic_payload;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetClassNameW, GetWindow, GetWindowThreadProcessId, IsWindowVisible,
};
use windows::core::BOOL;

use crate::tray_rules::WindowFacts;

/// Room for a class's name with its NUL: a class has at most 256 characters (`WNDCLASSEXW`,
/// Microsoft's page).
const MAX_CLASS_UNITS: usize = 257;

/// The first top-level window that is the app's own, `None` for none.
pub(super) fn app_window() -> Option<HWND> {
    let mut found: Option<HWND> = None;
    // SAFETY: `look_at` is called on this thread before the call returns, with the address of
    // `found`, which lives past it and which nothing else uses meanwhile.
    let result = unsafe { EnumWindows(Some(look_at), LPARAM((&raw mut found) as isize)) };
    // An error too when `look_at` ended the search, so only `found` counts.
    drop(result);
    found
}

/// Whether `window` is one of this process. One that is gone is not.
pub(super) fn is_ours(window: HWND) -> bool {
    let mut process = 0;
    // SAFETY: the call takes any window handle, also one of a window that is gone, and then
    // leaves `process`, this frame's, as it is.
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
    process == std::process::id()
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

fn is_app_window(window: HWND) -> bool {
    let mut class = [0_u16; MAX_CLASS_UNITS];
    // SAFETY: each call takes any window handle and fails for one that is gone. `class` is this
    // frame's, and the class's name is cut to it.
    let (is_visible, has_owner, class_len) = unsafe {
        (
            IsWindowVisible(window).as_bool(),
            GetWindow(window, GW_OWNER).is_ok(),
            GetClassNameW(window, &mut class),
        )
    };
    let class_len = usize::try_from(class_len).unwrap_or_default();
    WindowFacts {
        is_ours: is_ours(window),
        is_visible,
        has_owner,
        class: class.get(..class_len).unwrap_or_default(),
    }
    .is_app_window()
}
