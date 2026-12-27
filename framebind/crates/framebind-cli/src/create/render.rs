//! The template and its rendering. The template's files are embedded in the binary, since
//! `cargo install` installs the binary only.
//!
//! A text file's placeholders are `{{crate}}`, `{{crate_snake}}`, `{{library}}`,
//! `{{apple_library}}`, `{{apple_id}}`, `{{apple_platforms}}`, `{{desktop_platforms}}`, `{{executable}}`, `{{id}}`, `{{id_path}}`, `{{label}}`, `{{platforms}}`
//! and `{{version}}` ([`Values`]). The rendering reads the template once from start to end and
//! never reads an inserted value again, so a label may hold `{{`; a `{{` in the template that
//! starts no known placeholder fails the rendering.
//!
//! A line that holds only `{{#android}}`, `{{#ios}}`, `{{#mac}}`, `{{#apple}}` (the iPhone or
//! the Mac), `{{#linux}}`, `{{#windows}}` or `{{#desktop}}` (Linux or Windows) opens a block that is kept when the app builds for that platform and dropped, lines
//! and all, when it does not; a line that holds only the matching `{{/name}}` closes it. Blocks
//! do not nest. A block that is not closed, a close with no open, a nested block and a name that
//! is none of the seven fail the rendering like an unknown placeholder.
//!
//! A file is stored under the path it is written to, with these exceptions: `gitignore` and
//! `gitattributes` are written as `.gitignore` and `.gitattributes`, since Git would read them
//! in this repository; each `Cargo.toml.in` is written as `Cargo.toml`, since `cargo package`
//! leaves out a folder that holds a `Cargo.toml` (it is another package), and the published tool
//! would lose its template; the two Kotlin files, stored directly under `java/`, are written
//! into the folders of the application id (`{{id_path}}`); `cargo/config.toml` is written as
//! `.cargo/config.toml`, which cargo would read here; and a host crate's folder is `app-apple` or
//! `app-desktop` in the template and `<app>-apple` or `<app>-desktop` in the app.
//!
//! The four Gradle wrapper files and the Apple shell are bytes, copies of the framework's own
//! (`tests/pins.rs` compares them), and `gradlew` is the one file that gets the executable bits.
//! The placeholder icons are made by `icon` when the files are rendered; the template holds no
//! image.

use std::path::PathBuf;

use super::files::{Contents, FILES};
use super::icon::{placeholder_ico, placeholder_png};
use super::names::apple_id;
use crate::exit::Failure;
use crate::pins::FRAMEWORK_VERSION;
use crate::project::platforms::Platforms;

/// What a placeholder stands for in one app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Values {
    /// `{{crate}}`: the views crate, the folder's last part (`hello-app`).
    crate_name: String,
    /// `{{crate_snake}}`: the views crate as Rust code names it (`hello_app`).
    crate_snake: String,
    /// `{{library}}`: the Android library's `[lib] name`, the `.so` the activity loads
    /// (`hello_app_android`). The library's crate is `{{crate}}-android`.
    library: String,
    /// `{{id}}`: the application id (`com.example.hello_app`).
    id: String,
    /// `{{id_path}}`: the id's names joined by `/` (`com/example/hello_app`); as a whole part of
    /// a file's path, the folders of the activity's Kotlin package.
    id_path: String,
    /// `{{label}}`: the launcher label and the screen's title.
    label: String,
    /// `{{apple_id}}`: the bundle identifier, the application id with each `_` as `-`
    /// (`com.example.hello-app`).
    apple_id: String,
    /// `{{apple_library}}`: the Apple static library's `[lib] name` (`hello_app_apple`).
    apple_library: String,
    /// `{{platforms}}` and the blocks: the platforms the app builds for.
    platforms: Platforms,
    /// `{{platforms}}`: the list (`android,ios,mac,linux,windows`).
    platform_list: String,
    /// `{{apple_platforms}}`: its Apple part (`ios,mac`), as `apple.platforms` holds it.
    apple_platforms: String,
    /// `{{desktop_platforms}}`: its desktop part (`linux,windows`), as `desktop.platforms` holds it.
    desktop_platforms: String,
}

impl Values {
    /// The values for crate `crate_name`, application id `id` and label `label`, all already
    /// checked (`names`), for an app on every platform; `{{version}}` is the tool's own version.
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

    /// These values for an app that builds for `platforms` only.
    pub(crate) fn with_platforms(self, platforms: Platforms) -> Self {
        Self {
            platforms,
            platform_list: platforms.list(),
            apple_platforms: platforms.apple_list(),
            desktop_platforms: platforms.desktop_list(),
            ..self
        }
    }

    /// The value of placeholder `name`, written without its braces.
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

/// One rendered file: its path inside the app, its bytes, and whether it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rendered {
    pub(crate) path: PathBuf,
    pub(crate) bytes: Vec<u8>,
    pub(crate) executable: bool,
}

/// The placeholder icon files of the asset catalog's `AppIcon` set, as `Contents.json` names
/// them: file name and size in pixels.
pub(super) const ICONS: [(&str, u32); 7] = [
    ("AppIcon.png", 1024),
    ("AppIcon-mac-16.png", 16),
    ("AppIcon-mac-32.png", 32),
    ("AppIcon-mac-64.png", 64),
    ("AppIcon-mac-128.png", 128),
    ("AppIcon-mac-256.png", 256),
    ("AppIcon-mac-512.png", 512),
];

/// Where the icon files go in an app.
const ICON_FOLDER: [&str; 4] = ["apple", "App", "Assets.xcassets", "AppIcon.appiconset"];

/// Every file of the template that `values`' platforms need, rendered, and the placeholder icons of
/// an Apple app and of a Windows program.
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

/// The path of template file `path` inside the app, joined part by part, so each system's
/// separator is used.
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

/// `text` of template file `file` with the blocks of the platforms the app lacks dropped and
/// each placeholder replaced by its value. A `{{` that does not start a known placeholder
/// closed by `}}` fails: the template is part of the tool, so that is a broken build of the tool
/// (exit 1).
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

/// Whether the platform block `name` is kept for `platforms`; none for a name that is no block.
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

/// `text` without its block marker lines and without the lines of the blocks that do not hold.
fn select_blocks(file: &str, text: &str, values: &Values) -> Result<String, Failure> {
    let broken = || {
        Failure::step_failed(format!(
            "the template file {file} holds a broken platform block; this build of framebind is \
             broken"
        ))
    };
    let mut kept = String::with_capacity(text.len());
    // The open block: its name and whether its lines are kept.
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
