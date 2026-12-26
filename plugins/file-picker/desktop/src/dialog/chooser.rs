//! One showing of the common item dialog.

use std::slice;

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
    FOS_PATHMUSTEXIST, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};
use windows::core::{Error, HRESULT, PCWSTR, PWSTR};
use zeroize::{Zeroize, Zeroizing};

use super::apartment::Apartment;
use super::owner::app_window;
use crate::filter::Filter;
use crate::shell_source::{CLOSED_BY_USER, NO_DIALOG};
use crate::wide_path::MAX_PATH_UNITS;

const _: () = {
    use windows::Win32::Foundation::{ERROR_CANCELLED, REGDB_E_CLASSNOTREG};
    assert!(CLOSED_BY_USER == HRESULT::from_win32(ERROR_CANCELLED.0).0);
    assert!(NO_DIALOG == REGDB_E_CLASSNOTREG.0);
};

/// Shows the dialog on this thread, over the app's window, unless `is_wanted` says no just before
/// it would show. It runs its own message loop here until the user closed it. The shell's path of
/// the chosen file, without a NUL.
///
/// # Errors
///
/// The `HRESULT` of the call that failed; [`CLOSED_BY_USER`] when the user closed the dialog, or
/// it was not wanted.
pub(super) fn choose(
    filter: Option<&Filter>,
    is_wanted: &dyn Fn() -> bool,
) -> Result<Zeroizing<Vec<u16>>, i32> {
    // The first value here, so every COM object below is released before it ends.
    let _apartment = Apartment::enter()?;
    // SAFETY: the thread is in an apartment, there is no outer object, and the class makes the
    // interface asked for.
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.map_err(code)?;
    set_up(&dialog, filter).map_err(code)?;
    if !is_wanted() {
        return Err(CLOSED_BY_USER);
    }
    // SAFETY: the dialog is this thread's own. The window was there a moment ago; the call fails
    // for one that is gone.
    unsafe { dialog.Show(app_window()) }.map_err(code)?;
    // SAFETY: the dialog is this thread's own, and `Show` succeeded, so there is a result.
    let item = unsafe { dialog.GetResult() }.map_err(code)?;
    // SAFETY: the item is this thread's own.
    let path = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.map_err(code)?;
    // SAFETY: the shell gave the string to this caller, which frees it once, with the guard's drop.
    Ok(unsafe { ShellString::new(path) }.to_units())
}

/// Sets the dialog's options and its filter, before it shows.
pub(super) fn set_up(dialog: &IFileOpenDialog, filter: Option<&Filter>) -> Result<(), Error> {
    let options = FOS_FORCEFILESYSTEM
        | FOS_FILEMUSTEXIST
        | FOS_PATHMUSTEXIST
        | FOS_NOCHANGEDIR
        | FOS_DONTADDTORECENT;
    // SAFETY: the dialog is this thread's own and does not show yet.
    unsafe { dialog.SetOptions(dialog.GetOptions()? | options) }?;
    if let Some(filter) = filter {
        let types = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(filter.name.as_ptr()),
            pszSpec: PCWSTR(filter.patterns.as_ptr()),
        }];
        // SAFETY: the dialog is as above. Both texts end in a NUL (`Filter`) and outlive the
        // dialog: `choose` borrows them for longer than it holds it.
        unsafe { dialog.SetFileTypes(&types) }?;
    }
    Ok(())
}

/// The error's code alone. The error itself can hold a COM object, which goes here, in the
/// apartment.
fn code(error: Error) -> i32 {
    error.code().0
}

/// A string the shell allocated, wiped and freed when it drops.
pub(super) struct ShellString {
    text: PWSTR,
    /// Its length without its NUL; of a string over [`MAX_PATH_UNITS`], one more than that.
    len: usize,
}

impl ShellString {
    /// # Safety
    ///
    /// `text` is null, or a string with a NUL at its end from the COM task allocator that nothing
    /// else uses or frees.
    pub(super) unsafe fn new(text: PWSTR) -> ShellString {
        let is_end = |at: usize| {
            // SAFETY: every unit before `at` was read and is no NUL, so `at` is within the string
            // or its NUL.
            unsafe { *text.0.add(at) == 0 }
        };
        let len = if text.is_null() {
            0
        } else {
            (0..=MAX_PATH_UNITS)
                .find(|at| is_end(*at))
                .unwrap_or(MAX_PATH_UNITS + 1)
        };
        ShellString { text, len }
    }

    /// A copy without the NUL; empty for none.
    pub(super) fn to_units(&self) -> Zeroizing<Vec<u16>> {
        if self.text.is_null() {
            return Zeroizing::default();
        }
        // SAFETY: `new` read these `len` units, which nothing changes or frees before the drop.
        Zeroizing::new(unsafe { slice::from_raw_parts(self.text.0, self.len) }.to_vec())
    }

    pub(super) fn wipe(&mut self) {
        if !self.text.is_null() {
            // SAFETY: the `len` units are the string's, and this is its only user (`new`).
            unsafe { slice::from_raw_parts_mut(self.text.0, self.len) }.zeroize();
        }
    }
}

impl Drop for ShellString {
    fn drop(&mut self) {
        self.wipe();
        // SAFETY: the string, null or not, is from the COM task allocator and is freed here only
        // (`new`).
        unsafe { CoTaskMemFree(Some(self.text.0.cast_const().cast())) };
    }
}
