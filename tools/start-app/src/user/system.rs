//! The calls of Windows on the user's side.

use std::process::Command;

use start_app::APP_ID;
use windows::UI::Notifications::ToastNotificationManager;
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CLSIDFromString, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::Notifications::INotificationActivationCallback;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowThreadProcessId,
    IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, HSTRING, PCWSTR};

/// What Windows said, by its number: its text is in the machine's language.
fn code(what: &str, error: &windows::core::Error) -> String {
    format!("{what}: {:#010x}", error.code().0)
}

/// The thread's use of COM, for as long as the program runs.
pub fn enter() -> Result<(), String> {
    // SAFETY: no reserved pointer is passed.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
        .ok()
        .map_err(|e| code("COM", &e))
}

/// The app's notifications in the notification center: the group, the tag and the document of each.
pub fn center() -> Result<Vec<String>, String> {
    let read = || -> windows::core::Result<Vec<String>> {
        let list = ToastNotificationManager::History()?.GetHistoryWithId(&HSTRING::from(APP_ID))?;
        let mut toasts = Vec::new();
        for index in 0..list.Size()? {
            let toast = list.GetAt(index)?;
            let xml = toast.Content()?.GetXml()?;
            toasts.push(format!("{} {} {xml}", toast.Group()?, toast.Tag()?));
        }
        Ok(toasts)
    };
    read().map_err(|e| code("the notification center", &e))
}

/// A text of the app's key in the user's registry.
fn registered(value: &str) -> Result<String, String> {
    let key = HSTRING::from(format!(r"Software\Classes\AppUserModelId\{APP_ID}"));
    let mut units = [0_u16; 512];
    let mut size = u32::try_from(size_of_val(&units)).expect("a small text");
    // SAFETY: the names end in a NUL and live past the call. `units` is a live block of `size` bytes
    // and `size` a live `u32`, both this frame's.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            &HSTRING::from(value),
            RRF_RT_REG_SZ,
            None,
            Some(units.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    if read != ERROR_SUCCESS {
        return Err(format!("the app's key has no {value}: {}", read.0));
    }
    let end = units
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units.len());
    Ok(String::from_utf16_lossy(&units[..end]))
}

pub fn name_on_a_toast() -> Result<String, String> {
    registered("DisplayName")
}

/// What Windows does for a click: it calls the app's class with the notification's text, and starts
/// the app where no process has the class.
pub fn click(launch: &str) -> Result<(), String> {
    let class = HSTRING::from(registered("CustomActivator")?);
    // SAFETY: the text ends in a NUL and lives past the call.
    let class =
        unsafe { CLSIDFromString(PCWSTR(class.as_ptr())) }.map_err(|e| code("the class id", &e))?;
    // SAFETY: `class` is this frame's, and the thread uses COM (`enter`).
    let activator: INotificationActivationCallback =
        unsafe { CoCreateInstance(&raw const class, None, CLSCTX_LOCAL_SERVER) }
            .map_err(|e| code("the app's class", &e))?;
    // SAFETY: both texts end in a NUL and live past the call.
    unsafe { activator.Activate(&HSTRING::from(APP_ID), &HSTRING::from(launch), &[]) }
        .map_err(|e| code("the click", &e))
}

/// The process whose window is looked for, and the window.
struct Search {
    pid: u32,
    found: Option<HWND>,
}

/// The app's window: a visible one of the process with no owner that is not a console's.
pub fn window_of(pid: u32) -> Option<HWND> {
    let mut search = Search { pid, found: None };
    // SAFETY: `look_at` runs on this thread before the call returns, with the address of `search`,
    // which lives past it and which nothing else uses meanwhile.
    let ended = unsafe { EnumWindows(Some(look_at), LPARAM((&raw mut search) as isize)) };
    // An error too when `look_at` ended the search, so only what it found counts.
    drop(ended);
    search.found
}

/// # Safety
///
/// `search` is the address of a [`Search`] that this call alone uses.
unsafe extern "system" fn look_at(window: HWND, search: LPARAM) -> BOOL {
    // SAFETY: the caller's duty.
    let search = unsafe { &mut *(search.0 as *mut Search) };
    let mut pid = 0;
    let mut class = [0_u16; 257];
    // SAFETY: each call takes any window and fails for one that is gone. `pid` and `class` are this
    // frame's.
    let (is_app, class_len) = unsafe {
        GetWindowThreadProcessId(window, Some(&raw mut pid));
        let is_shown = IsWindowVisible(window).as_bool() && GetWindow(window, GW_OWNER).is_err();
        (
            is_shown && pid == search.pid,
            GetClassNameW(window, &mut class),
        )
    };
    let class = String::from_utf16_lossy(&class[..usize::try_from(class_len).unwrap_or(0)]);
    if is_app && !class.contains("Console") {
        search.found = Some(window);
    }
    BOOL::from(search.found.is_none())
}

pub fn is_in_front(pid: u32) -> bool {
    // SAFETY: the call takes nothing.
    window_of(pid) == Some(unsafe { GetForegroundWindow() })
}

/// Asks the window to close, as its own button does.
pub fn close(window: HWND) -> Result<(), String> {
    // SAFETY: the call takes any window and fails for one that is gone; the message has no pointer.
    unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }
        .map_err(|e| code("the close", &e))
}

/// How many processes of the program `name` run.
pub fn processes(name: &str) -> Result<usize, String> {
    let filter = format!("IMAGENAME eq {name}");
    let listed = Command::new("tasklist")
        .args(["/NH", "/FO", "CSV", "/FI", &filter])
        .output();
    let listed = listed.map_err(|e| format!("the list of processes: {:?}", e.kind()))?;
    if !listed.status.success() {
        return Err("the list of processes was not read".to_owned());
    }
    Ok(String::from_utf8_lossy(&listed.stdout)
        .matches(name)
        .count())
}
