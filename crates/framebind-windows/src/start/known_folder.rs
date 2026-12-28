//! The app's own folders, below the user's local app data.
//!
//! Windows derives that place from the variable `USERPROFILE`, so whoever starts the program
//! chooses it.

use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use framebind_core::AppFolders;
use framebind_host::app_folders::local_folders;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

/// Makes the folders of `app_id`. `None` when Windows names no place or one cannot be made.
pub(super) fn own_folders(app_id: &str) -> Option<AppFolders> {
    let folders = local_folders(app_id, &local_app_data()?)?;
    let all_there = [folders.files(), folders.no_backup(), folders.cache()]
        .into_iter()
        .all(|folder| fs::create_dir_all(folder).is_ok());
    all_there.then_some(folders)
}

fn local_app_data() -> Option<PathBuf> {
    // SAFETY: the folder's id is a constant, and no token means this process's user. After a
    // failure the `windows` crate drops the pointer it should free, which leaks at most one path.
    let text =
        unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: the call succeeded, so `text` is NUL-terminated and nothing else writes it.
    let path = PathBuf::from(OsString::from_wide(unsafe { text.as_wide() }));
    // SAFETY: `text` is the call's own block, which the caller has to free with this function. It
    // is not used again.
    unsafe { CoTaskMemFree(Some(text.as_ptr().cast_const().cast())) };
    Some(path)
}
