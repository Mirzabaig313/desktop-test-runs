//! The desktop settings of an app: `framebind-desktop.properties`, in the app's root folder, next
//! to the files of its other halves.
//!
//! Only this tool reads the file, as `framebind-apple.properties` (`apple`). The keys are
//! `desktop.platforms` (`linux`, `windows` or `linux,windows`), `desktop.crate` (the Cargo package
//! of the program), `desktop.title` (the window's title) and `desktop.id` (the app id: the
//! Wayland window's, and the name of the app's `.desktop` file), and `desktop.categories`, which an
//! app may leave out (where a Linux menu lists it). The title and the app id reach a
//! compositor or the OS, so they are checked here with the rules and limits the desktop hosts
//! check them with at start (`WindowIdentity` in `framebind-host`; `tests/pins.rs` compares the
//! limits). A key this tool does not know is refused, and so is every backslash in a setting: no
//! valid value needs an escape, and the value on the line is then the value that is used. Every
//! refusal is exit 2 and names the file and the key or the line, never a value.

use std::path::Path;

use super::apple::{is_cargo_package, is_label};
use super::platforms::Platforms;
use super::properties::Properties;
use super::{is_application_id, read_properties, refuse_line_faults, required_in};
use crate::exit::Failure;
use crate::pins::MAX_APP_ID_BYTES;
use crate::system::System;

/// The desktop settings file, in the app's root folder.
pub(crate) const DESKTOP_FILE: &str = "framebind-desktop.properties";

const PLATFORMS_KEY: &str = "desktop.platforms";
const CRATE_KEY: &str = "desktop.crate";
const TITLE_KEY: &str = "desktop.title";
const ID_KEY: &str = "desktop.id";

const CATEGORIES_KEY: &str = "desktop.categories";

const KEYS: [&str; 5] = [PLATFORMS_KEY, CRATE_KEY, TITLE_KEY, ID_KEY, CATEGORIES_KEY];

/// What `framebind-desktop.properties` holds, every value checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DesktopSettings {
    /// `desktop.platforms`: `linux`, `windows` or both, and no other.
    pub(crate) platforms: Platforms,
    /// `desktop.crate`: the Cargo package of the desktop program.
    pub(crate) crate_name: String,
    /// `desktop.title`: the window's title.
    pub(crate) title: String,
    /// `desktop.id`: the app id.
    pub(crate) id: String,
    /// `desktop.categories`, the one key an app may leave out: the menu's categories, each ended by a
    /// `;`, as the Linux desktop entry holds them.
    pub(crate) categories: Option<String>,
}

/// The desktop settings of the app whose root is `folder`; none when the app has no
/// `framebind-desktop.properties`. A file that cannot be read, a refused line, an unknown,
/// missing or malformed key: exit 2.
pub(crate) fn read_desktop(
    system: &dyn System,
    folder: &Path,
) -> Result<Option<DesktopSettings>, Failure> {
    let path = folder.join(DESKTOP_FILE);
    if !system.is_file(&path) {
        return Ok(None);
    }
    let properties = read_properties(system, &path, DESKTOP_FILE)?;
    refuse_line_faults(&properties, DESKTOP_FILE)?;
    refuse_unknown_keys_and_escapes(&properties)?;
    let platforms_list = required_in(&properties, DESKTOP_FILE, PLATFORMS_KEY)?;
    let crate_name = required_in(&properties, DESKTOP_FILE, CRATE_KEY)?;
    let title = required_in(&properties, DESKTOP_FILE, TITLE_KEY)?;
    let id = required_in(&properties, DESKTOP_FILE, ID_KEY)?;
    let platforms = Platforms::parse_desktop(&platforms_list)
        .ok_or_else(|| malformed(PLATFORMS_KEY, "linux, windows or linux,windows"))?;
    if !is_cargo_package(&crate_name) {
        return Err(malformed(CRATE_KEY, "a Cargo package name"));
    }
    if !is_label(&title) {
        return Err(malformed(
            TITLE_KEY,
            "a window title: 1 to 50 printable ASCII characters with no <, >, &, quote or \
             backslash, not starting with @ or ?, and with no space at either end",
        ));
    }
    if !is_app_id(&id) {
        return Err(malformed(
            ID_KEY,
            "an app id: 3 to 247 bytes, two or more names joined by dots, each a letter followed \
             by letters, digits or underscores",
        ));
    }
    let categories = match properties.get(CATEGORIES_KEY) {
        None => None,
        Some(list) => Some(entry_categories(list).ok_or_else(|| {
            malformed(
                CATEGORIES_KEY,
                "a list of categories: names of letters, digits and hyphens joined by ;",
            )
        })?),
    };
    Ok(Some(DesktopSettings {
        platforms,
        crate_name,
        title,
        id,
        categories,
    }))
}

/// `list` as a desktop entry's `Categories` holds it, with a `;` behind each name, the last one too
/// (which the file may leave out); none when a part is no name.
fn entry_categories(list: &str) -> Option<String> {
    let names = list.strip_suffix(';').unwrap_or(list);
    let is_name = |name: &str| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    };
    names.split(';').all(is_name).then(|| format!("{names};"))
}

/// The refusal of a value of `key`: it is not `what`.
fn malformed(key: &str, what: &str) -> Failure {
    Failure::setup(format!("{key} in {DESKTOP_FILE} is not {what}"))
}

fn refuse_unknown_keys_and_escapes(properties: &Properties) -> Result<(), Failure> {
    for (key, _, line) in properties.entries() {
        if !KEYS.contains(&key) {
            return Err(Failure::setup(format!(
                "line {line} of {DESKTOP_FILE} holds a key this tool does not know"
            )));
        }
    }
    if let Some(line) = properties.escaped_value_line() {
        return Err(Failure::setup(format!(
            "line {line} of {DESKTOP_FILE} holds a backslash in its value; write the value \
             without escapes"
        )));
    }
    Ok(())
}

/// An app id, as `desktop.id` takes it: an application id ([`is_application_id`], whose two names
/// make it 3 bytes at least) of at most [`MAX_APP_ID_BYTES`].
pub(crate) fn is_app_id(id: &str) -> bool {
    id.len() <= MAX_APP_ID_BYTES && is_application_id(id)
}
