//! The app's own folders on Linux: the places the XDG variables say
//! (`framebind_host::app_folders`), made for their owner only and checked before the app is given
//! them.
//!
//! The parts above an app's folder are the user's: a link there is followed, since people move
//! `~/.local/share` to another disk that way. The folder itself has to be a real one of this user's
//! that not everyone can write: a link there, or a folder of someone else, can lead what the app
//! writes to another reader. A folder that is there keeps its mode, and one its group can write is
//! taken. The check and the app's later use are two steps, so it holds where no other user can write
//! the folder above.
//!
//! The three are apart, asked of their real places: with the cache in one place with the files, or
//! inside them, an app that empties its cache would lose the user's files.
//!
//! A program that runs as root gets folders only where everything above them is root's. Started with a
//! user's `HOME` (`sudo` can keep it), it would leave folders there that the user's own start is then
//! refused.

use std::ffi::OsString;
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use framebind_core::AppFolders;
use framebind_host::app_folders::xdg_folders;

#[cfg(test)]
mod tests;

/// The mode of a folder the host makes, those above the app's among them: the owner's only, as the
/// XDG Base Directory Specification asks.
const NEW_FOLDER_MODE: u32 = 0o700;

/// The bit of a mode that lets everyone write.
const EVERYONE_WRITES: u32 = 0o002;

/// The user id of root.
const ROOT: u32 = 0;

/// The folders of the app `app_id` by the variables `variable` reads, each there, this user's and
/// apart from the others; `None` when one has no place, cannot be made or is refused.
pub(super) fn own_folders(
    app_id: &str,
    variable: impl Fn(&str) -> Option<OsString>,
) -> Option<AppFolders> {
    own_folders_of(app_id, variable, rustix::process::geteuid().as_raw())
}

/// [`own_folders`] for a process that makes files as `user_id`.
fn own_folders_of(
    app_id: &str,
    variable: impl Fn(&str) -> Option<OsString>,
    user_id: u32,
) -> Option<AppFolders> {
    let folders = xdg_folders(app_id, variable)?;
    are_made(&folders, user_id).then_some(folders)
}

/// Makes `folders` where they are missing, and says whether the app can have them (module docs).
fn are_made(folders: &AppFolders, user_id: u32) -> bool {
    let three = [folders.files(), folders.no_backup(), folders.cache()];
    // Asked of all before one is made, so that nothing is left behind.
    if user_id == ROOT && !three.iter().all(|folder| is_all_roots(folder)) {
        return false;
    }
    // The folder the files lie in is the app's too.
    let mut all = folders.files().parent().into_iter().chain(three);
    all.all(|folder| make_own(folder, user_id)) && are_apart(three)
}

/// Whether every folder that is there, `folder` itself and those above it with their links
/// followed, is root's.
fn is_all_roots(folder: &Path) -> bool {
    let is_roots = |path: &Path| fs::metadata(path).is_ok_and(|found| found.uid() == ROOT);
    let nearest = folder.ancestors().find_map(|at| fs::canonicalize(at).ok());
    nearest.is_some_and(|real| real.ancestors().all(is_roots))
}

/// Whether none of the `folders`, which are there, is another one or lies inside another, with every
/// link and `..` on the way followed. `false` when that cannot be asked.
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

/// Makes `folder` and what is missing above it, and says whether it is a folder of the user
/// `user_id` that not everyone can write, and no link.
fn make_own(folder: &Path, user_id: u32) -> bool {
    // Its answer is not needed: what is there afterwards decides.
    let _ = DirBuilder::new()
        .recursive(true)
        .mode(NEW_FOLDER_MODE)
        .create(folder);
    fs::symlink_metadata(folder).is_ok_and(|found| {
        found.is_dir() && found.uid() == user_id && found.mode() & EVERYONE_WRITES == 0
    })
}
