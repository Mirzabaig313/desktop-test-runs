//! The paths of an app's own folders on Linux and Windows, from its app id. The desktop hosts read
//! the system's values, make the folders and check them.
//!
//! | | `files()` | `no_backup()` | `cache()` |
//! | --- | --- | --- | --- |
//! | Linux | `$XDG_DATA_HOME/<app id>/files` | `$XDG_STATE_HOME/<app id>` | `$XDG_CACHE_HOME/<app id>` |
//! | Windows | `<local app data>\<folder>\files` | `<local app data>\<folder>\no_backup` | `<local app data>\<folder>\cache` |
//!
//! On Linux `files` is a folder of its own, since a program installed for one user has its `assets`
//! beside it: an app that erases its files keeps its pictures.
//!
//! Whoever starts the program can move the folders, through the variables on Linux and through
//! `USERPROFILE` on Windows.

use std::ffi::OsString;
#[cfg(any(windows, test))]
use std::path::Path;
use std::path::PathBuf;

use framebind_core::AppFolders;

use crate::AppConfig;
use crate::app_config::WindowIdentity;
#[cfg(any(windows, test))]
use crate::files::windows::names::is_refused_part;
use crate::host::Log;

/// Logged for an app that gets no folders. `app_folders()` is `None` then.
pub const NO_FOLDERS_LINE: &str = "limit=folders";

/// Adds the folders that `find` gives for the app id to `config`. Folders set by the app's own code
/// stay. Without an app id or a result, it logs [`NO_FOLDERS_LINE`] to `errors` and the app has no
/// folders.
pub fn with_app_folders(
    config: AppConfig,
    find: impl FnOnce(&str) -> Option<AppFolders>,
    errors: &Log,
) -> AppConfig {
    if config.has_folders() {
        return config;
    }
    let found = config
        .window_identity()
        .and_then(|identity| find(identity.app_id()));
    match found {
        Some(folders) => config.with_folders(folders),
        None => {
            errors(NO_FOLDERS_LINE);
            config
        }
    }
}

/// The folders of `app_id` by the XDG Base Directory Specification. `variable` reads the
/// environment. A variable that is unset or not an absolute path falls back to the default below
/// `HOME`. `None` for an invalid `app_id`, or when `HOME` is needed and not absolute.
pub fn xdg_folders(
    app_id: &str,
    variable: impl Fn(&str) -> Option<OsString>,
) -> Option<AppFolders> {
    if !WindowIdentity::is_app_id(app_id) {
        return None;
    }
    let absolute = |name: &str| {
        variable(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let folder = |name: &str, below_home: &str| {
        let base = absolute(name).or_else(|| Some(absolute("HOME")?.join(below_home)))?;
        Some(base.join(app_id))
    };
    let files = folder("XDG_DATA_HOME", ".local/share")?.join("files");
    let cache = folder("XDG_CACHE_HOME", ".cache")?;
    let no_backup = folder("XDG_STATE_HOME", ".local/state")?;
    AppFolders::new(files, cache, no_backup).ok()
}

/// The folders of `app_id` below `local_app_data`, the user's local app data on Windows. `None` for
/// an invalid `app_id`.
#[cfg(any(windows, test))]
pub fn local_folders(app_id: &str, local_app_data: &Path) -> Option<AppFolders> {
    let folder = local_app_data.join(windows_folder(app_id)?);
    AppFolders::new(
        folder.join("files"),
        folder.join("cache"),
        folder.join("no_backup"),
    )
    .ok()
}

/// The name of the app's folder on Windows: its id in lower case, since Windows ignores case. A `_`
/// in front keeps a name like `nul.example.app` from being read as a device, and no app id starts
/// with one. The secure store plugin uses the same name.
#[cfg(any(windows, test))]
fn windows_folder(app_id: &str) -> Option<String> {
    if !WindowIdentity::is_app_id(app_id) {
        return None;
    }
    let name = app_id.to_ascii_lowercase();
    // An app id never ends in a dot or space or has a reserved character, so only device names are
    // refused here.
    Some(if is_refused_part(&name) {
        format!("_{name}")
    } else {
        name
    })
}

#[cfg(test)]
mod tests;
