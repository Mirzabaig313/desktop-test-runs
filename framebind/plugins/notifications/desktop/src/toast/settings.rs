//! Windows' settings page for notifications.

use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::w;

use super::apartment::SingleThreaded;
use crate::toast_surface::NoToast;

/// Opens the page of every app's notifications. The address is fixed, so nothing of the app's or of
/// another program's reaches the shell.
pub(super) fn open() -> Result<(), NoToast> {
    // The shell may use COM for it, in an apartment of this kind.
    let _apartment = SingleThreaded::enter()?;
    let mut call = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).expect("a small structure"),
        // This thread has no message loop and ends soon.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: w!("ms-settings:notifications"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `call` is a live structure of the size it states. Its two texts are literals with a
    // NUL, and every other pointer in it is null.
    Ok(unsafe { ShellExecuteExW(&raw mut call) }?)
}
