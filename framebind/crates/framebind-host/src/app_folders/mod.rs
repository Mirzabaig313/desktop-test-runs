//! Where an app's own folders are on Linux and Windows, from the app's id: the paths, worked out
//! from what the system says, and their way into the app's config. The desktop hosts read the
//! system, make the folders and check them.
//!
//! | | `files()` | `no_backup()` | `cache()` |
//! | --- | --- | --- | --- |
//! | Linux | `$XDG_DATA_HOME/<app id>/files` | `$XDG_STATE_HOME/<app id>` | `$XDG_CACHE_HOME/<app id>` |
//! | Windows | `<local app data>\<folder>\files` | `<local app data>\<folder>\no_backup` | `<local app data>\<folder>\cache` |
//!
//! On Linux the files have a folder of their own below the app's, since a program installed for one
//! user has its `assets` there: an app that erases its files keeps its pictures.
//!
//! Whoever starts the program chooses where they are: on Linux through the variables, on Windows
//! through the program's variable `USERPROFILE`, which Windows itself follows when it says where the
//! local app data is. Another place holds none of the app's files.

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

/// The line of an app that gets no folders: `app_folders()` answers `None` there.
pub const NO_FOLDERS_LINE: &str = "limit=folders";

/// `config` with the folders that `find` gives for its app id, before the app is built. Folders
/// that the app's own code named stay, and `find` is not asked. A config with no app id, and one
/// `find` has none for, goes on without folders after [`NO_FOLDERS_LINE`] on `errors`.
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

/// The folders of the app `app_id` by the XDG Base Directory Specification, from the values
/// `variable` gives: `XDG_DATA_HOME`, `XDG_STATE_HOME` and `XDG_CACHE_HOME`, and for one that is
/// unset or not an absolute path `.local/share`, `.local/state` and `.cache` below `HOME`. `None`
/// when `HOME` is needed and is no absolute path, and for an `app_id` that is none
/// ([`WindowIdentity::is_app_id`]), so that it names one folder and no path.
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

/// The folders of the app `app_id` below `local_app_data`, the user's local app data on Windows.
/// `None` for an `app_id` that is none, and when the paths are none [`AppFolders`] takes.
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

/// The name of the app's one folder on Windows: its id in lower case, since Windows takes no
/// notice of case, with a `_` in front when Windows would read the name as a device's
/// (`nul.example.app`). No id starts with `_`, so two apps never meet. The secure store plugin's
/// Windows half keeps its files in the folder of the same name.
#[cfg(any(windows, test))]
fn windows_folder(app_id: &str) -> Option<String> {
    if !WindowIdentity::is_app_id(app_id) {
        return None;
    }
    let name = app_id.to_ascii_lowercase();
    // An app id ends in no dot or space and has no character a file name refuses, so only a
    // device's name is left to refuse.
    Some(if is_refused_part(&name) {
        format!("_{name}")
    } else {
        name
    })
}

#[cfg(test)]
mod tests;
