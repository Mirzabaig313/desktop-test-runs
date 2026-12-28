//! Finds the folder of a program's assets.
//!
//! It is derived from the program's own path only. Whoever starts the program could set variables
//! like `APPDIR` or `XDG_DATA_DIRS`, so none is read.

use std::path::{Path, PathBuf};

use crate::app_config::WindowIdentity;

/// Linux packages install programs in `bin` and their data in `share`.
const BIN_READS_SHARE: bool = cfg!(target_os = "linux");

/// The assets folder of the running program, which may not exist.
pub(super) fn program_assets(app_id: &str) -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    // On Windows the path can be a link. Linux resolves it already.
    let program = std::fs::canonicalize(program).ok()?;
    assets_folder(&program, app_id, BIN_READS_SHARE)
}

/// `assets` beside `program`, or `../share/<app_id>/assets` for a program in `bin` with
/// `bin_reads_share`. An invalid `app_id` gives `None` there, so it can never be a path.
fn assets_folder(program: &Path, app_id: &str, bin_reads_share: bool) -> Option<PathBuf> {
    let folder = program.parent()?;
    let in_bin = folder.file_name().is_some_and(|name| name == "bin");
    if !(bin_reads_share && in_bin) {
        return Some(folder.join("assets"));
    }
    if !WindowIdentity::is_app_id(app_id) {
        return None;
    }
    let share = folder.parent()?.join("share");
    Some(share.join(app_id).join("assets"))
}

#[cfg(test)]
mod tests;
