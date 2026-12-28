//! Creates and checks the app's own folders at the places the XDG variables name.
//!
//! Links above an app's folder are followed, since people move `~/.local/share` to another disk
//! that way. The folder itself must be a real one that belongs to this user and is not writable by
//! everyone. Otherwise the app's files could end up where someone else reads them. The check and
//! the later use are separate steps, so this holds only if no other user can write the folder
//! above.
//!
//! The folders must not overlap, or an app that empties its cache would delete the user's files.
//!
//! A program running as root gets folders only where everything above them belongs to root. `sudo`
//! can keep the user's `HOME`, and the folders root leaves there would be refused at the user's own
//! start.

use std::ffi::OsString;
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use framebind_core::AppFolders;
use framebind_host::app_folders::xdg_folders;

#[cfg(test)]
mod tests;

/// Owner only, as the XDG Base Directory Specification asks.
const NEW_FOLDER_MODE: u32 = 0o700;

const EVERYONE_WRITES: u32 = 0o002;

const ROOT: u32 = 0;

/// The folders of the app `app_id`. `None` if one has no place, cannot be created or is refused.
pub(super) fn own_folders(
    app_id: &str,
    variable: impl Fn(&str) -> Option<OsString>,
) -> Option<AppFolders> {
    own_folders_of(app_id, variable, rustix::process::geteuid().as_raw())
}

/// [`own_folders`] with the process's effective user id as an argument.
fn own_folders_of(
    app_id: &str,
    variable: impl Fn(&str) -> Option<OsString>,
    user_id: u32,
) -> Option<AppFolders> {
    let folders = xdg_folders(app_id, variable)?;
    are_made(&folders, user_id).then_some(folders)
}

/// Creates missing folders and returns whether the app can have them all.
fn are_made(folders: &AppFolders, user_id: u32) -> bool {
    let three = [folders.files(), folders.no_backup(), folders.cache()];
    // Checked before any is created, so nothing is left behind.
    if user_id == ROOT && !three.iter().all(|folder| is_all_roots(folder)) {
        return false;
    }
    // The parent of the files folder belongs to the app too.
    let mut all = folders.files().parent().into_iter().chain(three);
    all.all(|folder| make_own(folder, user_id)) && are_apart(three)
}

/// Whether the existing part of `folder`'s real path belongs to root.
fn is_all_roots(folder: &Path) -> bool {
    let is_roots = |path: &Path| fs::metadata(path).is_ok_and(|found| found.uid() == ROOT);
    let nearest = folder.ancestors().find_map(|at| fs::canonicalize(at).ok());
    nearest.is_some_and(|real| real.ancestors().all(is_roots))
}

/// Whether no folder is the same as another or inside it, with links and `..` resolved.
fn are_apart(folders: [&Path; 3]) -> bool {
    let real: io::Result<Vec<PathBuf>> = folders.into_iter().map(fs::canonicalize).collect();
    real.is_ok_and(|real| {
        let is_in_another = |at: usize| {
            let mut all = real.iter().enumerate();
            all.any(|(other, path)| other != at && real[at].starts_with(path))
        };
        !(0..real.len()).any(is_in_another)
    })
}

/// Creates `folder` if needed and returns whether it is a real folder of `user_id` that is not
/// writable by everyone.
fn make_own(folder: &Path, user_id: u32) -> bool {
    // The result is not needed, the check below decides.
    let _ = DirBuilder::new()
        .recursive(true)
        .mode(NEW_FOLDER_MODE)
        .create(folder);
    fs::symlink_metadata(folder).is_ok_and(|found| {
        found.is_dir() && found.uid() == user_id && found.mode() & EVERYONE_WRITES == 0
    })
}
