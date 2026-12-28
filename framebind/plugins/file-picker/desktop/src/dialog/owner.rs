//! The app's own window, looked up when a dialog is about to show.

use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_text::unwind::drop_panic_payload;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetClassNameW, GetWindow, GetWindowThreadProcessId, IsWindowVisible,
};
use windows::core::BOOL;

use crate::owner_rule::WindowFacts;

/// With the NUL. A class name has at most 256 characters (`WNDCLASSEXW`).
const MAX_CLASS_UNITS: usize = 257;

pub(super) fn app_window() -> Option<HWND> {
    let mut found: Option<HWND> = None;
    // SAFETY: `look_at` is called on this thread before the call returns, with the address of
    // `found`, which outlives the call and which nothing else uses meanwhile.
    let result = unsafe { EnumWindows(Some(look_at), LPARAM((&raw mut found) as isize)) };
    // Also an error when `look_at` ended the search, so only `found` counts.
    drop(result);
    found
}

/// `EnumWindows`' callback. It ends the search at the app's window and puts it in `found`.
///
/// # Safety
///
/// `found` is the address of an `Option<HWND>` that this call alone uses.
unsafe extern "system" fn look_at(window: HWND, found: LPARAM) -> BOOL {
    let is_app_window = catch_unwind(AssertUnwindSafe(|| is_app_window(window)));
    let is_app_window = is_app_window.unwrap_or_else(|payload| {
        drop_panic_payload(payload);
        false
    });
    if is_app_window {
        // SAFETY: `found` is valid by this function's contract.
        unsafe { *(found.0 as *mut Option<HWND>) = Some(window) };
    }
    BOOL::from(!is_app_window)
}

/// False for a window that is gone by now.
fn is_app_window(window: HWND) -> bool {
    let mut process = 0;
    let mut class = [0_u16; MAX_CLASS_UNITS];
    // SAFETY: each call takes any window handle and fails for a window that is gone. `process` and
    // `class` are live and are written before each call returns. The class name is cut to its
    // array.
    let (is_visible, has_owner, class_len) = unsafe {
        GetWindowThreadProcessId(window, Some(&raw mut process));
        (
            IsWindowVisible(window).as_bool(),
            GetWindow(window, GW_OWNER).is_ok(),
            GetClassNameW(window, &mut class),
        )
    };
    let class_len = usize::try_from(class_len).unwrap_or_default();
    WindowFacts {
        is_ours: process == std::process::id(),
        is_visible,
        has_owner,
        class: class.get(..class_len).unwrap_or_default(),
    }
    .is_app_window()
}
