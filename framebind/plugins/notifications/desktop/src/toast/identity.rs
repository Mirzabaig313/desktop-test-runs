//! The process's app id, and a new class id.

use windows::Win32::System::Com::{CoCreateGuid, CoTaskMemFree};
use windows::Win32::UI::Shell::GetCurrentProcessExplicitAppUserModelID;

use crate::toast_rules::identity::ClassId;

/// The app id that `SetCurrentProcessExplicitAppUserModelID` gave the process; `None` when nobody
/// set one, and for one that is no UTF-16.
pub(super) fn app_id() -> Option<String> {
    // SAFETY: the call takes nothing but the place for its answer, which the `windows` crate gives.
    let id = unsafe { GetCurrentProcessExplicitAppUserModelID() }.ok()?;
    if id.is_null() {
        return None;
    }
    // SAFETY: a call that succeeded gives a text that ends in a NUL and is the caller's alone; it is
    // read before it is freed.
    let text = unsafe { id.to_string() }.ok();
    // SAFETY: the page has the caller free this text with `CoTaskMemFree`, once, and nothing uses it
    // afterwards.
    unsafe { CoTaskMemFree(Some(id.0.cast_const().cast())) };
    text
}

pub(super) fn new_class() -> Option<ClassId> {
    // SAFETY: as in `app_id`.
    let class = unsafe { CoCreateGuid() }.ok()?;
    ClassId::new(class.to_u128())
}
