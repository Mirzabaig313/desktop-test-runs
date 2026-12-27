//! Which folder holds a program's assets.
//!
//! One rule gives one folder, from the program's own path. There is no second place to look, so
//! nothing can be put in front of the real one, and no environment variable is read (`APPDIR`,
//! `XDG_DATA_DIRS`): whoever starts the program sets those.

use std::path::{Path, PathBuf};

use crate::app_config::WindowIdentity;

/// Whether a program in a folder named `bin` has its assets below `share`, as Linux packages lay
/// their files out.
const BIN_READS_SHARE: bool = cfg!(target_os = "linux");

/// The assets folder of the running program, whether it exists or not; `None` when the program's
/// path cannot be read.
pub(super) fn program_assets(app_id: &str) -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    // For Windows, which may name a link the program was started through. Linux answers the
    // program's own path with its links resolved.
    let program = std::fs::canonicalize(program).ok()?;
    assets_folder(&program, app_id, BIN_READS_SHARE)
}

/// The assets folder of the program at `program` (absolute, its links resolved): `assets` beside
/// it, or, with `bin_reads_share` and a program in a folder named `bin`,
/// `../share/<app_id>/assets`. `None` there for an `app_id` that is none
/// ([`WindowIdentity::is_app_id`]), so that it names one folder and no path.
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
