//! The build number, the window's display affinity, its title bar's theme, and the session's
//! lock messages, on Windows.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::OnceLock;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::System::ErrorReporting::{WER_FAULT_REPORTING_FLAG_NOHEAP, WerSetFlags};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity;
use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WINDOW_DISPLAY_AFFINITY};
use windows::core::{BOOL, s, w};

/// `RtlGetVersion`'s type: it fills the record and answers an `NTSTATUS`, 0 for success.
type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;

/// The build number of this Windows, read once; 0 when it cannot be read, which the callers take
/// as the oldest build.
pub(crate) fn os_build() -> u32 {
    static BUILD: OnceLock<u32> = OnceLock::new();
    *BUILD.get_or_init(read_build)
}

fn read_build() -> u32 {
    // SAFETY: `ntdll.dll` is loaded in every process and never unloaded; the name is a
    // constant. The address `GetProcAddress` answers is `RtlGetVersion`'s, whose type is
    // [`RtlGetVersion`] (`wdm.h`). The record outlives the call and carries its own size.
    unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else {
            return 0;
        };
        let Some(address) = GetProcAddress(ntdll, s!("RtlGetVersion")) else {
            return 0;
        };
        let get_version: RtlGetVersion = std::mem::transmute(address);
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..OSVERSIONINFOW::default()
        };
        if get_version(&mut info) != 0 {
            return 0;
        }
        info.dwBuildNumber
    }
}

/// Sets the window's display affinity to `affinity` (`crate::security::display_affinity`);
/// false when Windows refuses.
pub(crate) fn set_display_affinity(hwnd: HWND, affinity: u32) -> bool {
    // SAFETY: the window is this thread's and not destroyed (the caller's), and the value is one
    // of `winuser.h`'s.
    unsafe { SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(affinity)) }.is_ok()
}

/// Makes the title bar dark or light; false when Windows refuses, as a build before 22000 does.
pub(crate) fn set_title_dark(hwnd: HWND, dark: bool) -> bool {
    let value = BOOL::from(dark);
    // SAFETY: the window is this thread's and not destroyed (the caller's); the value is a
    // `BOOL` that outlives the call, and its size is given.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const value).cast::<c_void>(),
            size_of::<BOOL>() as u32,
        )
    }
    .is_ok()
}

/// Has Windows send the window `WM_WTSSESSION_CHANGE` for this session's lock and unlock; false
/// when it refuses, and a lock then does not move the app to the background.
pub(crate) fn watch_session(hwnd: HWND) -> bool {
    // SAFETY: the window is this thread's and not destroyed (the caller's).
    unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }.is_ok()
}

/// Ends [`watch_session`]'s messages, before the window is destroyed. A window that was not
/// watched is refused, which changes nothing.
pub(crate) fn unwatch_session(hwnd: HWND) {
    // SAFETY: as in `watch_session`.
    let _ = unsafe { WTSUnRegisterSessionNotification(hwnd) };
}

/// Asks Windows Error Reporting to leave the heap out of this process's crash dumps (desktop
/// spec §14.4), so a dump holds no secret of the heap; false when it refuses. A full dump the
/// user set up (`LocalDumps`) is not changed by it.
pub(crate) fn leave_heap_out_of_crash_dumps() -> bool {
    // SAFETY: the call takes a flag of `werapi.h`'s and touches nothing of this process.
    unsafe { WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP) }.is_ok()
}

/// The window's display affinity as Windows reports it, for the tests; `None` when refused.
#[cfg(test)]
pub(crate) fn display_affinity_of(hwnd: HWND) -> Option<u32> {
    let mut affinity = 0;
    // SAFETY: the window is this thread's (the caller's); the number outlives the call.
    unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) }
        .ok()
        .map(|()| affinity)
}
