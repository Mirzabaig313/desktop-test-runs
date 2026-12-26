//! The icon in the notification area (`Shell_NotifyIconW`). It has no callback message, so the
//! shell sends the window nothing for it.

use std::os::windows::ffi::OsStrExt;

use windows::Win32::Foundation::{
    ERROR_SUCCESS, ERROR_TIMEOUT, GetLastError, HWND, LPARAM, SetLastError, WPARAM,
};
use windows::Win32::UI::Shell::{
    ExtractIconExW, NIF_ICON, NIF_INFO, NIF_REALTIME, NIF_TIP, NIIF_RESPECT_QUIET_TIME, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NOTIFY_ICON_MESSAGE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, FindWindowW, HICON, IDI_APPLICATION, LoadIconW, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_NULL,
};
use windows::core::{PCWSTR, w};
use zeroize::Zeroize;

use crate::tray_rules::{Refusal, TIMED_OUT, Taskbar, fill, refusal};
use crate::tray_surface::{Balloon, Notice};

const _: () = assert!(TIMED_OUT == ERROR_TIMEOUT.0);

/// The one icon's number below its window, which is the app's: picked once and without a meaning, so
/// that it is hardly the number of an icon the app has there itself. It stays, since Windows 11 keeps the user's
/// choice of the icon's place by the program and this number.
const ICON_ID: u32 = 0x4B7D;

// The size of the structure on 64-bit Windows, which `cbSize` states.
const _: () = assert!(size_of::<NOTIFYICONDATAW>() == 976);

/// How long the shell has to answer, after a call of the notification area failed, before it
/// counts as silent.
const MAX_SHELL_ANSWER_MS: u32 = 1_000;

pub(super) fn add(window: HWND, name: &str) -> Result<(), Refusal> {
    // Lives past the call, by which the shell has its own copy.
    let icon = AppIcon::load();
    let mut data = IconData::of(window);
    data.put(&Notice {
        tip: name,
        balloon: Balloon::Keep,
    });
    if let Some(handle) = icon.handle() {
        data.0.uFlags |= NIF_ICON;
        data.0.hIcon = handle;
    }
    notify(NIM_ADD, &data)
}

pub(super) fn change(window: HWND, notice: &Notice<'_>) -> Result<(), Refusal> {
    let mut data = IconData::of(window);
    data.put(notice);
    notify(NIM_MODIFY, &data)
}

/// A change of nothing, which the shell refuses where it has no such icon.
pub(super) fn find(window: HWND) -> Result<(), Refusal> {
    notify(NIM_MODIFY, &IconData::of(window))
}

pub(super) fn delete(window: HWND) -> Result<(), Refusal> {
    notify(NIM_DELETE, &IconData::of(window))
}

/// What one call tells the shell. Its texts are wiped when it drops; it stays in one place, so no
/// move leaves a copy.
pub(super) struct IconData(pub(super) Box<NOTIFYICONDATAW>);

impl IconData {
    /// The icon's name alone: no flag is set, so the shell reads no other field.
    pub(super) fn of(window: HWND) -> IconData {
        let mut data: Box<NOTIFYICONDATAW> = Box::default();
        data.cbSize = u32::try_from(size_of::<NOTIFYICONDATAW>()).expect("a small structure");
        data.hWnd = window;
        data.uID = ICON_ID;
        IconData(data)
    }

    pub(super) fn put(&mut self, notice: &Notice<'_>) {
        let data = &mut self.0;
        data.uFlags |= NIF_TIP;
        fill(&mut data.szTip, notice.tip);
        match notice.balloon {
            Balloon::Keep => {}
            // An empty text takes the balloon away.
            Balloon::Empty => data.uFlags |= NIF_INFO,
            Balloon::Raise(text) => {
                // Real time: one that cannot show at once never does, so none comes after a lock.
                data.uFlags |= NIF_INFO | NIF_REALTIME;
                data.dwInfoFlags = NIIF_RESPECT_QUIET_TIME;
                fill(&mut data.szInfo, text);
            }
        }
    }
}

impl Drop for IconData {
    fn drop(&mut self) {
        self.0.szTip.zeroize();
        self.0.szInfo.zeroize();
    }
}

/// One call of the notification area. It sends the shell's window a message and waits for the
/// answer, for seconds when Explorer hangs; the shell sets that limit.
fn notify(message: NOTIFY_ICON_MESSAGE, data: &IconData) -> Result<(), Refusal> {
    // SAFETY: `data` is a live structure of the size it states, which the call only reads and
    // keeps no pointer to; each text in it ends in a NUL (`fill`). The last error is this thread's.
    let (is_done, last_error) = unsafe {
        // So that an old error is not read as this call's.
        SetLastError(ERROR_SUCCESS);
        let is_done = Shell_NotifyIconW(message, &raw const *data.0).as_bool();
        (is_done, GetLastError())
    };
    if is_done {
        return Ok(());
    }
    Err(refusal(last_error.0, taskbar()))
}

/// Asks the shell's own window for an answer. Its class's name is not in Microsoft's pages; every
/// Explorer has it, and with no such window there is no notification area.
pub(super) fn taskbar() -> Taskbar {
    // SAFETY: the class's name is a literal with a NUL.
    let Ok(window) = (unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }) else {
        return Taskbar::Missing;
    };
    // SAFETY: the message says nothing and carries no pointer. The call takes a window that is
    // gone by now, and fails for it.
    let answer = unsafe {
        SendMessageTimeoutW(
            window,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            MAX_SHELL_ANSWER_MS,
            None,
        )
    };
    if answer.0 == 0 {
        Taskbar::Silent
    } else {
        Taskbar::Answers
    }
}

/// The picture of the icon.
pub(super) enum AppIcon {
    /// The program file's first icon, destroyed with this value.
    Own(HICON),
    /// Windows' own for a program, which nobody destroys; `None` when it does not load.
    System(Option<HICON>),
}

impl AppIcon {
    pub(super) fn load() -> AppIcon {
        first_icon_of_program().map_or_else(
            || {
                // SAFETY: with no module, the name is one of Windows' own icons.
                AppIcon::System(unsafe { LoadIconW(None, IDI_APPLICATION) }.ok())
            },
            AppIcon::Own,
        )
    }

    pub(super) fn handle(&self) -> Option<HICON> {
        match self {
            AppIcon::Own(icon) => Some(*icon),
            AppIcon::System(icon) => *icon,
        }
    }
}

impl Drop for AppIcon {
    fn drop(&mut self) {
        if let AppIcon::Own(icon) = self {
            // SAFETY: `ExtractIconExW` made the icon for this value alone. A failure leaves one
            // small icon until the process ends.
            let _ = unsafe { DestroyIcon(*icon) };
        }
    }
}

fn first_icon_of_program() -> Option<HICON> {
    let program = std::env::current_exe().ok()?;
    let path: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
    let mut icon = HICON::default();
    // SAFETY: the path ends in a NUL and lives past the call; `icon` has room for the one small
    // icon that is asked for.
    unsafe { ExtractIconExW(PCWSTR(path.as_ptr()), 0, None, Some(&raw mut icon), 1) };
    // Null for a program without one, and after an error.
    (!icon.is_invalid()).then_some(icon)
}
