//! Fills in the template, whose files are embedded in the binary.
//!
//! A text file holds placeholders such as `{{crate}}` ([`Values`]) and platform blocks. A block
//! starts with a line `{{#android}}` and ends with a line `{{/android}}`, and is kept when the app
//! is for that platform. Blocks do not nest. Inserted values are not searched for placeholders.
//!
//! Some files have another name in the template than in the app. Git would read `gitignore` and
//! `gitattributes` under their real names, cargo would read `.cargo/config.toml`, and `cargo
//! package` leaves out a folder with a `Cargo.toml`, so those files end in `.in`.

use std::path::PathBuf;

use super::files::{Contents, FILES};
use super::icon::{placeholder_ico, placeholder_png};
use super::names::apple_id;
use crate::exit::Failure;
use crate::pins::FRAMEWORK_VERSION;
use crate::project::platforms::Platforms;

/// The values of the placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Values {
    /// `{{crate}}`: the views crate, such as `hello-app`.
    crate_name: String,
    /// `{{crate_snake}}` and `{{executable}}`: the same name in Rust code, `hello_app`.
    crate_snake: String,
    /// `{{library}}`: the Android library, `hello_app_android`.
    library: String,
    /// `{{id}}`: the application id, `com.example.hello_app`.
    id: String,
    /// `{{id_path}}`: `com/example/hello_app`.
    id_path: String,
    /// `{{label}}`: the app's name in the launcher and in its title.
    label: String,
    /// `{{apple_id}}`: the bundle identifier, `com.example.hello-app`.
    apple_id: String,
    /// `{{apple_library}}`: the Apple static library, `hello_app_apple`.
    apple_library: String,
    /// Decides which blocks are kept.
    platforms: Platforms,
    /// `{{platforms}}`: `android,ios,mac,linux,windows`.
    platform_list: String,
    /// `{{apple_platforms}}`: `ios,mac`.
    apple_platforms: String,
    /// `{{desktop_platforms}}`: `linux,windows`.
    desktop_platforms: String,
}

impl Values {
    /// The values of an app for every platform. The names were checked before (`names`).
    pub(crate) fn new(crate_name: &str, id: &str, label: &str) -> Self {
        let crate_snake = crate_name.replace('-', "_");
        Self {
            crate_name: crate_name.to_owned(),
            library: format!("{crate_snake}_android"),
            apple_library: format!("{crate_snake}_apple"),
            crate_snake,
            apple_id: apple_id(id),
            id: id.to_owned(),
            id_path: id.replace('.', "/"),
            label: label.to_owned(),
            platforms: Platforms::ALL,
            platform_list: Platforms::ALL.list(),
            apple_platforms: Platforms::ALL.apple_list(),
            desktop_platforms: Platforms::ALL.desktop_list(),
        }
    }

    /// The same app for `platforms` only.
    pub(crate) fn with_platforms(self, platforms: Platforms) -> Self {
        Self {
            platforms,
            platform_list: platforms.list(),
            apple_platforms: platforms.apple_list(),
            desktop_platforms: platforms.desktop_list(),
            ..self
        }
    }

    /// `name` is written without its braces.
    fn get(&self, name: &str) -> Option<&str> {
        Some(match name {
            "crate" => &self.crate_name,
            "crate_snake" => &self.crate_snake,
            "library" => &self.library,
            "apple_id" => &self.apple_id,
            "apple_library" => &self.apple_library,
            "executable" => &self.crate_snake,
            "platforms" => &self.platform_list,
            "apple_platforms" => &self.apple_platforms,
            "desktop_platforms" => &self.desktop_platforms,
            "id" => &self.id,
            "id_path" => &self.id_path,
            "label" => &self.label,
            "version" => FRAMEWORK_VERSION,
            _ => return None,
        })
    }
}

/// A file of the new app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rendered {
    pub(crate) path: PathBuf,
    pub(crate) bytes: Vec<u8>,
    pub(crate) executable: bool,
}

/// The placeholder icons of the asset catalog, with their size in pixels. `Contents.json` names the
/// same files.
pub(super) const ICONS: [(&str, u32); 7] = [
    ("AppIcon.png", 1024),
    ("AppIcon-mac-16.png", 16),
    ("AppIcon-mac-32.png", 32),
    ("AppIcon-mac-64.png", 64),
    ("AppIcon-mac-128.png", 128),
    ("AppIcon-mac-256.png", 256),
    ("AppIcon-mac-512.png", 512),
];

const ICON_FOLDER: [&str; 4] = ["apple", "App", "Assets.xcassets", "AppIcon.appiconset"];

/// Renders the files of the app's platforms and makes the placeholder icons.
pub(crate) fn render(values: &Values) -> Result<Vec<Rendered>, Failure> {
    let mut rendered = Vec::with_capacity(FILES.len());
    for file in FILES
        .iter()
        .filter(|file| file.needs.applies(values.platforms))
    {
        let bytes = match file.contents {
            Contents::Text(text) => fill(file.source, text, values)?.into_bytes(),
            Contents::Bytes(bytes) => bytes.to_vec(),
        };
        rendered.push(Rendered {
            path: app_path(file.path, values)?,
            bytes,
            executable: file.executable,
        });
    }
    if values.platforms.apple() {
        rendered.extend(ICONS.iter().map(|(name, size)| Rendered {
            path: ICON_FOLDER.iter().chain([name]).collect(),
            bytes: placeholder_png(*size),
            executable: false,
        }));
    }
    if values.platforms.windows {
        rendered.push(Rendered {
            path: app_path("crates/{{crate}}-desktop/icon.ico", values)?,
            bytes: placeholder_ico(),
            executable: false,
        });
    }
    Ok(rendered)
}

/// The path in the app, with the system's own separator.
fn app_path(path: &str, values: &Values) -> Result<PathBuf, Failure> {
    let mut joined = PathBuf::new();
    for part in path.split('/') {
        if part == "{{id_path}}" {
            joined.extend(values.id.split('.'));
        } else {
            joined.push(fill(path, part, values)?);
        }
    }
    Ok(joined)
}

/// Fills in one text. `file` names the template file in the error. An unknown placeholder is a bug
/// of the tool, not of the app.
pub(crate) fn fill(file: &str, text: &str, values: &Values) -> Result<String, Failure> {
    let unknown = || {
        Failure::step_failed(format!(
            "the template file {file} holds an unknown placeholder; this build of framebind is \
             broken"
        ))
    };
    let selected = select_blocks(file, text, values)?;
    let mut filled = String::with_capacity(selected.len());
    let mut rest = selected.as_str();
    while let Some(start) = rest.find("{{") {
        filled.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after.find("}}").ok_or_else(unknown)?;
        filled.push_str(values.get(&after[..end]).ok_or_else(unknown)?);
        rest = &after[end + 2..];
    }
    filled.push_str(rest);
    Ok(filled)
}

/// Whether the block `name` is kept. `None` for an unknown name.
fn block_holds(name: &str, platforms: Platforms) -> Option<bool> {
    Some(match name {
        "android" => platforms.android,
        "ios" => platforms.ios,
        "mac" => platforms.mac,
        "apple" => platforms.apple(),
        "linux" => platforms.linux,
        "windows" => platforms.windows,
        "desktop" => platforms.desktop(),
        _ => return None,
    })
}

/// Drops the marker lines, and the blocks of platforms the app is not for.
fn select_blocks(file: &str, text: &str, values: &Values) -> Result<String, Failure> {
    let broken = || {
        Failure::step_failed(format!(
            "the template file {file} holds a broken platform block; this build of framebind is \
             broken"
        ))
    };
    let mut kept = String::with_capacity(text.len());
    // The name of the open block, and whether it is kept.
    let mut open: Option<(&str, bool)> = None;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if let Some(name) = bare
            .strip_prefix("{{#")
            .and_then(|rest| rest.strip_suffix("}}"))
        {
            let holds = block_holds(name, values.platforms).ok_or_else(broken)?;
            if open.replace((name, holds)).is_some() {
                return Err(broken());
            }
        } else if let Some(name) = bare
            .strip_prefix("{{/")
            .and_then(|rest| rest.strip_suffix("}}"))
        {
            match open.take() {
                Some((opened, _)) if opened == name => {}
                _ => return Err(broken()),
            }
        } else if open.is_none_or(|(_, holds)| holds) {
            kept.push_str(line);
        }
    }
    if open.is_some() {
        return Err(broken());
    }
    Ok(kept)
}
