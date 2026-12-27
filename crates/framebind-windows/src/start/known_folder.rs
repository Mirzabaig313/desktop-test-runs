//! The app's own folders on Windows: below the user's local app data, which does not roam.
//!
//! This crate reads no variable for the place, but Windows does: a program that is started with
//! another `USERPROFILE` is given the folder below that one (seen on 2026-12-27). So whoever starts
//! the program chooses its folders. The folders get the access list they inherit.

use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use framebind_core::AppFolders;
use framebind_host::app_folders::local_folders;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

/// The folders of the app `app_id`, each there; `None` when Windows names no place or one cannot
/// be made.
pub(super) fn own_folders(app_id: &str) -> Option<AppFolders> {
    let folders = local_folders(app_id, &local_app_data()?)?;
    let all_there = [folders.files(), folders.no_backup(), folders.cache()]
        .into_iter()
        .all(|folder| fs::create_dir_all(folder).is_ok());
    all_there.then_some(folders)
}

/// The folder of the user's local app data, as Windows says it now.
fn local_app_data() -> Option<PathBuf> {
    // SAFETY: the folder's id is a constant that lives for ever, and no token means this process's
    // user. The call's page has the caller free its text on a failure too. The `windows` crate drops
    // that pointer: a text there would stay until the process ends, once for the one call of a start.
    let text =
        unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: the call succeeded, so `text` is a text with an ending zero that nothing else writes.
    let path = PathBuf::from(OsString::from_wide(unsafe { text.as_wide() }));
    // SAFETY: `text` is the call's own block, which its page tells the caller to free with this
    // function. It is freed once, here, after `path` took a copy, and not used again.
    unsafe { CoTaskMemFree(Some(text.as_ptr().cast_const().cast())) };
    Some(path)
}
