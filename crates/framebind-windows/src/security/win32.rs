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

/// `wdm.h`. Answers an `NTSTATUS`, 0 for success.
type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;

/// The build number of Windows, or 0 when it cannot be read.
pub(crate) fn os_build() -> u32 {
    static BUILD: OnceLock<u32> = OnceLock::new();
    *BUILD.get_or_init(read_build)
}

fn read_build() -> u32 {
    // SAFETY: `ntdll.dll` is loaded in every process and never unloaded. The address is
    // `RtlGetVersion`'s, which has the type above. The record outlives the call and carries its own
    // size.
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

/// False when Windows refuses.
pub(crate) fn set_display_affinity(hwnd: HWND, affinity: u32) -> bool {
    // SAFETY: the caller passes a live window of this thread, and the value is one of
    // `winuser.h`'s.
    unsafe { SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(affinity)) }.is_ok()
}

/// False when Windows refuses, as builds before 22000 do.
pub(crate) fn set_title_dark(hwnd: HWND, dark: bool) -> bool {
    let value = BOOL::from(dark);
    // SAFETY: the caller passes a live window of this thread. The value is a `BOOL` that outlives
    // the call, and its size is given.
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

/// Makes Windows send the window `WM_WTSSESSION_CHANGE` for this session. False when it refuses.
pub(crate) fn watch_session(hwnd: HWND) -> bool {
    // SAFETY: the caller passes a live window of this thread.
    unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }.is_ok()
}

/// Call it before the window is destroyed. It does nothing for a window that is not watched.
pub(crate) fn unwatch_session(hwnd: HWND) {
    // SAFETY: as in `watch_session`.
    let _ = unsafe { WTSUnRegisterSessionNotification(hwnd) };
}

/// Asks Windows Error Reporting to leave the heap, which may hold secrets, out of this process's
/// crash dumps. Full dumps that the user set up (`LocalDumps`) still have it.
pub(crate) fn leave_heap_out_of_crash_dumps() -> bool {
    // SAFETY: the call takes a flag from `werapi.h` and no pointer.
    unsafe { WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP) }.is_ok()
}

#[cfg(test)]
pub(crate) fn display_affinity_of(hwnd: HWND) -> Option<u32> {
    let mut affinity = 0;
    // SAFETY: the caller passes a live window of this thread, and `affinity` outlives the call.
    unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) }
        .ok()
        .map(|()| affinity)
}
