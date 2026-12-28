//! The Apple settings of an app, `framebind-apple.properties` in its root folder. Only this tool
//! reads the file.
//!
//! A key the tool does not know is refused, since a mistyped one would otherwise do nothing. A
//! refusal names the key or the line, never a value.

use std::path::Path;

use super::platforms::Platforms;
use super::properties::Properties;
use super::{is_bundle_id, is_cargo_package, read_properties, refuse_line_faults, required_in};
use crate::exit::Failure;
use crate::pins::MAX_WINDOW_TITLE_BYTES;
use crate::system::System;

pub(crate) const APPLE_FILE: &str = "framebind-apple.properties";

const PLATFORMS_KEY: &str = "apple.platforms";
const ID_KEY: &str = "apple.id";
const NAME_KEY: &str = "apple.name";
const TEAM_KEY: &str = "apple.team";
const CRATE_KEY: &str = "apple.crate";

const KEYS: [&str; 5] = [PLATFORMS_KEY, ID_KEY, NAME_KEY, TEAM_KEY, CRATE_KEY];

const TEAM_ID_CHARS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppleSettings {
    /// `ios`, `mac` or both.
    pub(crate) platforms: Platforms,
    /// The bundle identifier.
    pub(crate) id: String,
    /// The name below the app's icon.
    pub(crate) name: String,
    /// The developer team's id, or empty. A build with `--profile` compares it with the profile's
    /// teams.
    pub(crate) team: String,
    /// The Cargo package of the Apple static library.
    pub(crate) crate_name: String,
}

/// `None` when the app has no `framebind-apple.properties`.
pub(crate) fn read_apple(
    system: &dyn System,
    folder: &Path,
) -> Result<Option<AppleSettings>, Failure> {
    let path = folder.join(APPLE_FILE);
    if !system.is_file(&path) {
        return Ok(None);
    }
    let properties = read_properties(system, &path, APPLE_FILE)?;
    refuse_line_faults(&properties, APPLE_FILE)?;
    refuse_unknown_keys(&properties)?;
    let platforms_list = required_in(&properties, APPLE_FILE, PLATFORMS_KEY)?;
    let id = required_in(&properties, APPLE_FILE, ID_KEY)?;
    let name = required_in(&properties, APPLE_FILE, NAME_KEY)?;
    let crate_name = required_in(&properties, APPLE_FILE, CRATE_KEY)?;
    let team = properties.get(TEAM_KEY).unwrap_or_default().to_owned();
    let platforms = Platforms::parse_apple(&platforms_list)
        .ok_or_else(|| malformed(PLATFORMS_KEY, "ios, mac or ios,mac"))?;
    if !is_bundle_id(&id) {
        return Err(malformed(
            ID_KEY,
            "a bundle identifier (two or more names joined by dots, each a letter followed by \
             letters, digits or hyphens)",
        ));
    }
    if !is_label(&name) {
        return Err(malformed(
            NAME_KEY,
            "1 to 50 printable ASCII characters with no <, >, &, quote or backslash, and not \
             starting with @ or ?",
        ));
    }
    if !team.is_empty() && !is_team_id(&team) {
        return Err(malformed(
            TEAM_KEY,
            "empty and not a team id of 10 capital letters and digits",
        ));
    }
    if !is_cargo_package(&crate_name) {
        return Err(malformed(CRATE_KEY, "a Cargo package name"));
    }
    Ok(Some(AppleSettings {
        platforms,
        id,
        name,
        team,
        crate_name,
    }))
}

fn malformed(key: &str, what: &str) -> Failure {
    Failure::setup(format!("{key} in {APPLE_FILE} is not {what}"))
}

fn refuse_unknown_keys(properties: &Properties) -> Result<(), Failure> {
    for (key, _, line) in properties.entries() {
        if !KEYS.contains(&key) {
            return Err(Failure::setup(format!(
                "line {line} of {APPLE_FILE} holds a key this tool does not know"
            )));
        }
    }
    Ok(())
}

/// Whether `label` can be an app's name on every platform.
///
/// Android reads a leading `@` or `?` as a reference. A space at either end is refused, so a label
/// is never blank.
pub(crate) fn is_label(label: &str) -> bool {
    const REFUSED: [char; 6] = ['<', '>', '&', '"', '\'', '\\'];
    let printable = label
        .chars()
        .all(|character| character.is_ascii_graphic() || character == ' ');
    let fits = (1..=MAX_WINDOW_TITLE_BYTES).contains(&label.len());
    printable
        && fits
        && !label.contains(REFUSED)
        && !label.starts_with(['@', '?', ' '])
        && !label.ends_with(' ')
}

/// Ten capital letters or digits.
pub(crate) fn is_team_id(team: &str) -> bool {
    team.len() == TEAM_ID_CHARS
        && team
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}
