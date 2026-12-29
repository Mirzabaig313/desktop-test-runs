//! The desktop settings of an app, `framebind-desktop.properties` in its root folder. Only this
//! tool reads the file.
//!
//! The title and the app id follow the rules the desktop hosts check at start (`WindowIdentity` in
//! `framebind-host`). No valid value needs an escape, so a backslash is refused. A refusal names
//! the key or the line, never a value.

use std::path::Path;

use super::apple::is_label;
use super::platforms::Platforms;
use super::properties::Properties;
use super::{
    is_application_id, is_cargo_package, read_properties, refuse_line_faults, required_in,
};
use crate::exit::Failure;
use crate::pins::MAX_APP_ID_BYTES;
use crate::system::System;

pub(crate) const DESKTOP_FILE: &str = "framebind-desktop.properties";

const PLATFORMS_KEY: &str = "desktop.platforms";
const CRATE_KEY: &str = "desktop.crate";
const TITLE_KEY: &str = "desktop.title";
const ID_KEY: &str = "desktop.id";

const CATEGORIES_KEY: &str = "desktop.categories";

const TIMESTAMP_KEY: &str = "windows.timestamp";

const KEYS: [&str; 6] = [
    PLATFORMS_KEY,
    CRATE_KEY,
    TITLE_KEY,
    ID_KEY,
    CATEGORIES_KEY,
    TIMESTAMP_KEY,
];

const MAX_ADDRESS_BYTES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DesktopSettings {
    /// `linux`, `windows` or both.
    pub(crate) platforms: Platforms,
    /// The Cargo package of the desktop program.
    pub(crate) crate_name: String,
    /// The window's title.
    pub(crate) title: String,
    /// The app id: the Wayland window's, and the name of the `.desktop` file.
    pub(crate) id: String,
    /// The categories of the Linux menu, each followed by `;`. The file may leave them out.
    pub(crate) categories: Option<String>,
    /// The timestamp server of a signed Windows release. The file may leave it out.
    pub(crate) timestamp: Option<String>,
}

/// `None` when the app has no `framebind-desktop.properties`.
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
    let timestamp = properties.get(TIMESTAMP_KEY).map(str::to_owned);
    if !timestamp.as_deref().is_none_or(is_server_address) {
        return Err(malformed(
            TIMESTAMP_KEY,
            "the address of a timestamp server: http:// or https://, a host name, and if needed a \
             port and a path of letters, digits, -, ., _, ~ and /",
        ));
    }
    Ok(Some(DesktopSettings {
        platforms,
        crate_name,
        title,
        id,
        categories,
        timestamp,
    }))
}

/// The value of `Categories` in a desktop entry, which ends in `;`. The file may leave that one
/// out.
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

/// Whether `text` is an address with nothing in it but a host, a port and a path: no user name, no
/// query and no escape. The tool prints it.
fn is_server_address(text: &str) -> bool {
    let rest = text
        .strip_prefix("http://")
        .or_else(|| text.strip_prefix("https://"));
    let Some(rest) = rest.filter(|_| text.len() <= MAX_ADDRESS_BYTES) else {
        return false;
    };
    let (server, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match server.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (server, None),
    };
    let is_label = |label: &str| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    };
    let is_port = |port: &str| {
        port.bytes().all(|byte| byte.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|port| port != 0)
    };
    host.split('.').all(is_label)
        && port.is_none_or(is_port)
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte))
}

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

/// An application id of at most [`MAX_APP_ID_BYTES`].
pub(crate) fn is_app_id(id: &str) -> bool {
    id.len() <= MAX_APP_ID_BYTES && is_application_id(id)
}
