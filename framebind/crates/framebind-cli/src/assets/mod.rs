//! The app's own pictures: the folder `assets` in its root, which every Apple, Linux and Windows
//! build ships. Gradle packs the same folder into the APK.
//!
//! What the framework's reader refuses as a path, and what a phone's or a computer's disk could take
//! for another file, stops the build. `scripts/build-apple.sh` has the same rules, but copies
//! [`LEFT_BY_FILE_MANAGERS`] too.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::exit::Failure;
use crate::pins::MAX_ASSET_PATH_BYTES;
use crate::system::{EntryKind, SharedMode, System};

/// The folder's name, in the app and in what ships.
const FOLDER: &str = "assets";

/// What Finder and Explorer leave in a folder that was opened. It does not ship.
const LEFT_BY_FILE_MANAGERS: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];

/// A file or a folder below [`FOLDER`].
struct Entry {
    /// Its path below the folder, with `/`.
    path: String,
    is_folder: bool,
}

/// The assets of an app, checked.
pub(crate) struct Assets {
    folder: PathBuf,
    /// A folder comes before what is in it.
    entries: Vec<Entry>,
}

impl Assets {
    /// Reads and checks the assets of the app in `app`. `None` when it has no such folder.
    pub(crate) fn find(system: &dyn System, app: &Path) -> Result<Option<Self>, Failure> {
        let folder = app.join(FOLDER);
        match system.kind(&folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(unreadable("")),
            Ok(EntryKind::Folder) => {}
            Ok(EntryKind::Link) => return Err(linked("")),
            Ok(EntryKind::File | EntryKind::Other) => {
                return Err(Failure::setup(
                    "assets in the app's folder is not a folder; it is the place of the app's \
                     pictures",
                ));
            }
        }
        let entries = entries_below(system, &folder)?;
        Ok(Some(Self { folder, entries }))
    }

    /// Copies the folder into `parent`, readable for every user. `shown` is how messages call
    /// `parent`.
    pub(crate) fn copy_into(
        &self,
        system: &dyn System,
        parent: &Path,
        shown: &str,
    ) -> Result<(), Failure> {
        let place = parent.join(FOLDER);
        let make_folder = |folder: &Path| {
            system
                .create_dir_all(folder)
                .and_then(|()| system.set_mode(folder, SharedMode::Runs))
        };
        let uncopied = |path: &str| {
            Failure::step_failed(format!("{} cannot be copied into {shown}", named(path)))
        };
        make_folder(&place).map_err(|_| uncopied(""))?;
        for Entry { path, is_folder } in &self.entries {
            let to = below(&place, path);
            if *is_folder {
                make_folder(&to).map_err(|_| uncopied(path))?;
                continue;
            }
            system
                .copy_file(&below(&self.folder, path), &to)
                .and_then(|()| system.set_mode(&to, SharedMode::Reads))
                .map_err(|error| match error.kind() {
                    ErrorKind::AlreadyExists => merged(path, shown),
                    _ => uncopied(path),
                })?;
        }
        self.check_copy(system, &place, shown)
    }

    /// A disk can take two names for one, such as two spellings of an accented letter. The copy
    /// then holds fewer entries.
    fn check_copy(&self, system: &dyn System, place: &Path, shown: &str) -> Result<(), Failure> {
        let copied = entries_below(system, place)?;
        if copied.len() == self.entries.len() {
            return Ok(());
        }
        let is_missing = |entry: &&Entry| !copied.iter().any(|copy| copy.path == entry.path);
        let missing = self.entries.iter().find(is_missing);
        Err(merged(missing.map_or("", |entry| &entry.path), shown))
    }
}

/// Everything below `folder`, checked, in an order that depends on the names alone.
fn entries_below(system: &dyn System, folder: &Path) -> Result<Vec<Entry>, Failure> {
    let mut entries = Vec::new();
    let mut waiting = vec![String::new()];
    while let Some(parent) = waiting.pop() {
        let names = system
            .list_dir(&below(folder, &parent))
            .map_err(|_| unreadable(&parent))?;
        let mut lowercase = HashMap::new();
        for name in names {
            if LEFT_BY_FILE_MANAGERS.iter().any(|left| name == *left) {
                continue;
            }
            let start = if parent.is_empty() { "" } else { "/" };
            let path = format!("{parent}{start}{}", name.to_string_lossy());
            if name.to_str().is_none_or(|name| !is_name(name)) || path.len() > MAX_ASSET_PATH_BYTES
            {
                return Err(Failure::setup(format!(
                    "{} is not a path an app can load: a name is UTF-8 with no control character, \
                     : or \\, and a path below assets has at most {MAX_ASSET_PATH_BYTES} bytes",
                    named(&path)
                )));
            }
            if let Some(other) = lowercase.insert(path.to_ascii_lowercase(), path.clone()) {
                return Err(Failure::setup(format!(
                    "{} and {} differ only in case, and some systems take them for one; rename one",
                    named(&other),
                    named(&path)
                )));
            }
            let is_folder = match system.kind(&below(folder, &path)) {
                Ok(EntryKind::File) => false,
                Ok(EntryKind::Folder) => true,
                Ok(EntryKind::Link) => return Err(linked(&path)),
                Ok(EntryKind::Other) => {
                    return Err(Failure::setup(format!(
                        "{} is neither a file nor a folder; take it out",
                        named(&path)
                    )));
                }
                Err(_) => return Err(unreadable(&path)),
            };
            if is_folder {
                waiting.push(path.clone());
            }
            entries.push(Entry { path, is_folder });
        }
    }
    Ok(entries)
}

/// The rule of `framebind-core`'s `AssetPath` for one name, and no `\`, which its reader refuses on
/// Windows.
fn is_name(name: &str) -> bool {
    let is_refused = |byte: u8| byte.is_ascii_control() || matches!(byte, b':' | b'\\');
    !matches!(name, "" | "." | "..") && !name.bytes().any(is_refused)
}

/// Joins name by name, since `/` separates nothing in Windows' `\\?\` form.
fn below(folder: &Path, path: &str) -> PathBuf {
    let names = path.split('/').filter(|name| !name.is_empty());
    names.fold(folder.to_path_buf(), |folder, name| folder.join(name))
}

/// The path for a message, from the app's folder on. A control character would reach the terminal,
/// so it is shown as an escape.
fn named(path: &str) -> String {
    let mut text = String::from(FOLDER);
    if !path.is_empty() {
        text.push('/');
    }
    for character in path.chars() {
        if character.is_control() {
            text.extend(character.escape_default());
        } else {
            text.push(character);
        }
    }
    text
}

fn linked(path: &str) -> Failure {
    Failure::setup(format!(
        "{} is a symbolic link; put the file or the folder itself there",
        named(path)
    ))
}

fn unreadable(path: &str) -> Failure {
    Failure::setup(format!("{} cannot be read", named(path)))
}

fn merged(path: &str, shown: &str) -> Failure {
    Failure::step_failed(format!(
        "{} is lost in {shown}, whose disk takes two names of assets for one; rename one",
        named(path)
    ))
}
