//! Finding the app: the nearest `framebind-app.properties` (the Android manifest),
//! `framebind-apple.properties` (the Apple settings, `apple`) or `framebind-desktop.properties`
//! (the settings for Linux and Windows, `desktop`) at or above the current folder, the
//! keys the tool needs before Gradle runs, and the Android SDK the Gradle root names. Which
//! platforms an app has follows from which files it holds.
//!
//! The Gradle plugin reads and checks the whole manifest at build time; [`find`] reads
//! `app.android.project`, `app.android.module` (default `:app`), `app.rust.workspace` and
//! `app.android.id`, as `scripts/build-android.sh` does, and [`manifest`] gives `add` the whole
//! file for `app.rust.crate` and the plugin entries. Both refuse what the plugin's line
//! scan refuses (`ManifestLineScan`: a key given twice, a backslash in a key, a continued line,
//! a malformed `\u` escape), and `find` checks the id and the module with the plugin's patterns
//! (`ManifestValidator`), since the id reaches `adb` and the module names a folder. No message
//! quotes a value or a key from the file; each names the file, the key or the line.

pub(crate) mod apple;
pub(crate) mod desktop;
pub(crate) mod included;
pub(crate) mod platforms;
pub(crate) mod properties;
pub(crate) mod targets;
pub(crate) mod version;
pub(crate) mod workspace;

#[cfg(test)]
pub(crate) mod tests;

use std::path::{Path, PathBuf};

use crate::exit::Failure;
use crate::system::System;
use crate::tools::is_absolute_entry;
use properties::{LineError, LineProblem, Properties};

/// The app's manifest file, in the app's root folder.
pub(crate) const MANIFEST_FILE: &str = "framebind-app.properties";

/// The Gradle module of the app when the manifest names none.
pub(crate) const DEFAULT_MODULE: &str = ":app";

/// The Gradle root's file that holds `sdk.dir`.
const LOCAL_PROPERTIES_FILE: &str = "local.properties";

const ID_KEY: &str = "app.android.id";
const PROJECT_KEY: &str = "app.android.project";
const MODULE_KEY: &str = "app.android.module";
const WORKSPACE_KEY: &str = "app.rust.workspace";
const SDK_DIR_KEY: &str = "sdk.dir";

/// An app the tool found, with its paths joined to the manifest's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct App {
    /// The folder that holds the manifest.
    pub(crate) folder: PathBuf,
    pub(crate) manifest: PathBuf,
    /// The Gradle root: `app.android.project` in `folder`.
    pub(crate) android_project: PathBuf,
    /// The app's Gradle module (`:app`).
    pub(crate) android_module: String,
    /// The Cargo workspace: `app.rust.workspace` in `folder`.
    pub(crate) rust_workspace: PathBuf,
    pub(crate) android_id: String,
}

/// Where the Android SDK's folder came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SdkSource {
    /// `sdk.dir` in the Gradle root's `local.properties`.
    LocalProperties,
    /// The `ANDROID_HOME` variable.
    AndroidHome,
}

/// The Android SDK the build uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sdk {
    /// The SDK's folder, absolute; whether it exists is the caller's check.
    pub(crate) folder: PathBuf,
    pub(crate) source: SdkSource,
}

/// The folder of the nearest `framebind-app.properties`, `framebind-apple.properties` or
/// `framebind-desktop.properties` at or above the current folder, up to the file system root (on Windows the drive root, by the same `Path::parent` rule); none
/// outside an app, so `doctor` tells "no app here" from a broken manifest without [`find`]'s
/// refusal. A current folder that cannot be read: exit 2.
pub(crate) fn locate(system: &dyn System) -> Result<Option<PathBuf>, Failure> {
    let start = system
        .current_dir()
        .map_err(|_| Failure::setup("the current folder cannot be read"))?;
    Ok(start
        .ancestors()
        .find(|folder| {
            [MANIFEST_FILE, apple::APPLE_FILE, desktop::DESKTOP_FILE]
                .iter()
                .any(|file| system.is_file(&folder.join(file)))
        })
        .map(Path::to_path_buf))
}

/// Finds the app from the current folder up: the first folder holding `framebind-app.properties`,
/// up to the file system root (on Windows the drive root, by the same `Path::parent` rule).
/// No manifest, a manifest that cannot be read, a refused line, or a missing or malformed key:
/// exit 2.
pub(crate) fn find(system: &dyn System) -> Result<App, Failure> {
    let Some(folder) = locate(system)? else {
        return Err(Failure::setup(
            "no framebind-app.properties in this folder or above; run framebind create \
             <folder> to start an app",
        ));
    };
    let manifest = folder.join(MANIFEST_FILE);
    if !system.is_file(&manifest) {
        return Err(no_android_half(system, &folder));
    }
    let properties = read_properties(system, &manifest, MANIFEST_FILE)?;
    refuse_what_the_plugin_refuses(&properties)?;
    let android_id = required(&properties, ID_KEY)?;
    if !is_application_id(&android_id) {
        return Err(Failure::setup(
            "app.android.id in framebind-app.properties is not an application id (two or more \
             names joined by dots, each a letter followed by letters, digits or underscores)",
        ));
    }
    let android_module = properties
        .get(MODULE_KEY)
        .filter(|module| !module.is_empty())
        .unwrap_or(DEFAULT_MODULE)
        .to_owned();
    if !is_gradle_path(&android_module) {
        return Err(Failure::setup(
            "app.android.module in framebind-app.properties is not a Gradle project path such \
             as :app",
        ));
    }
    Ok(App {
        android_project: folder.join(required(&properties, PROJECT_KEY)?),
        rust_workspace: workspace_folder(&properties, &folder)?,
        android_module,
        android_id,
        folder,
        manifest,
    })
}

/// The names Windows keeps for devices, in lowercase: Windows matches them without case and
/// with or without an extension part (`CON`, `con.txt`), and a file or folder with one of them
/// as its name cannot be made there, so an app made on another system could not be checked out
/// on Windows. The list includes `com0` and `lpt0`, which newer Windows versions keep too
/// (unchecked against a Windows page here).
const WINDOWS_DEVICE_NAMES: [&str; 24] = [
    "con", "prn", "aux", "nul", "com0", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
    "com8", "com9", "lpt0", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Whether Windows keeps `name`, in any case, for a device. A name with an extension part is not
/// looked at.
pub(crate) fn is_windows_device_name(name: &str) -> bool {
    WINDOWS_DEVICE_NAMES
        .iter()
        .any(|device| name.eq_ignore_ascii_case(device))
}

/// The refusal of an Android command in an app with no Android manifest: it names the files the
/// app has, and how the halves it does have are built.
fn no_android_half(system: &dyn System, folder: &Path) -> Failure {
    let has = |file: &str| system.is_file(&folder.join(file));
    let files = [apple::APPLE_FILE, desktop::DESKTOP_FILE]
        .into_iter()
        .filter(|file| has(file))
        .collect::<Vec<_>>()
        .join(" and ");
    let apple_hint = if has(apple::APPLE_FILE) {
        "; for its Apple half name a platform: framebind run or framebind build with mac, ios-sim \
         or ios"
    } else {
        ""
    };
    let settings = desktop::read_desktop(system, folder).ok().flatten();
    let hint = |builds: bool, text: &'static str| if builds { text } else { "" };
    let linux_hint = hint(
        settings.as_ref().is_some_and(|has| has.platforms.linux),
        "; for Linux: framebind run linux or framebind build linux",
    );
    let windows_hint = hint(
        settings.as_ref().is_some_and(|has| has.platforms.windows),
        "; for Windows: framebind run windows or framebind build windows",
    );
    Failure::setup(format!(
        "{MANIFEST_FILE} is not in this app's folder, and this command works on the Android half \
         (the app has {files} only){apple_hint}{linux_hint}{windows_hint}"
    ))
}

/// The Android SDK: `sdk.dir` in `<gradle_root>/local.properties` (that key only), else
/// `ANDROID_HOME`; none when neither is set (an empty value counts as unset). Outside an app
/// (`gradle_root` none) only `ANDROID_HOME`. A value that is not an absolute path, or a
/// `local.properties` that cannot be read or has a refused line: exit 2.
pub(crate) fn android_sdk(
    system: &dyn System,
    gradle_root: Option<&Path>,
) -> Result<Option<Sdk>, Failure> {
    if let Some(folder) = local_sdk_dir(system, gradle_root)? {
        return Ok(Some(Sdk {
            folder,
            source: SdkSource::LocalProperties,
        }));
    }
    let Some(value) = system.var("ANDROID_HOME").filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let absolute = value
        .to_str()
        .is_some_and(|text| is_absolute_entry(system.os(), text));
    if !absolute {
        return Err(Failure::setup("ANDROID_HOME is not an absolute path"));
    }
    Ok(Some(Sdk {
        folder: PathBuf::from(value),
        source: SdkSource::AndroidHome,
    }))
}

/// `sdk.dir` from the Gradle root's `local.properties`, when the file exists and sets it.
fn local_sdk_dir(
    system: &dyn System,
    gradle_root: Option<&Path>,
) -> Result<Option<PathBuf>, Failure> {
    let Some(root) = gradle_root else {
        return Ok(None);
    };
    let file = root.join(LOCAL_PROPERTIES_FILE);
    if !system.is_file(&file) {
        return Ok(None);
    }
    let properties = read_properties(system, &file, LOCAL_PROPERTIES_FILE)?;
    let Some(value) = properties
        .get(SDK_DIR_KEY)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    if !is_absolute_entry(system.os(), value) {
        return Err(Failure::setup(
            "sdk.dir in local.properties is not an absolute path",
        ));
    }
    Ok(Some(PathBuf::from(value)))
}

/// The app's Cargo workspace: the folder `app.rust.workspace` of `framebind-app.properties` names,
/// from the app's folder `folder`, not tidied. A missing or empty key: exit 2.
pub(crate) fn workspace_folder(properties: &Properties, folder: &Path) -> Result<PathBuf, Failure> {
    Ok(folder.join(required(properties, WORKSPACE_KEY)?))
}

/// The app's whole manifest, read and checked as [`find`] reads it, for a command that needs
/// more than the four keys (`add`: `app.rust.crate` and the plugin entries).
pub(crate) fn manifest(system: &dyn System, app: &App) -> Result<Properties, Failure> {
    let properties = read_properties(system, &app.manifest, MANIFEST_FILE)?;
    refuse_what_the_plugin_refuses(&properties)?;
    Ok(properties)
}

/// Reads and parses the properties file at `path`, named `name` in a refusal. A leading
/// byte-order mark is skipped, as the plugin skips it.
pub(crate) fn read_properties(
    system: &dyn System,
    path: &Path,
    name: &str,
) -> Result<Properties, Failure> {
    let bytes = system
        .read(path)
        .map_err(|_| Failure::setup(format!("{name} cannot be read")))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| Failure::setup(format!("{name} is not UTF-8 text; save it as UTF-8")))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    properties::parse(text).map_err(|error| line_failure(name, error))
}

fn line_failure(name: &str, error: LineError) -> Failure {
    let what = match error.problem {
        LineProblem::Continued => {
            "ends in a backslash; a value continued on the next line is not accepted"
        }
        LineProblem::MalformedUnicodeEscape => "holds a malformed \\u escape",
    };
    Failure::setup(format!("line {} of {name} {what}", error.line))
}

/// The plugin's line scan on top of `Properties`' rules: a key given twice and a key written
/// with a backslash are refused, so the key on each line is the key the plugin loads.
fn refuse_what_the_plugin_refuses(properties: &Properties) -> Result<(), Failure> {
    refuse_line_faults(properties, MANIFEST_FILE)
}

/// A key given twice and a key written with a backslash in the file `file`, which is refused
/// naming the line.
fn refuse_line_faults(properties: &Properties, file: &str) -> Result<(), Failure> {
    if let Some(line) = properties.escaped_key_line() {
        return Err(Failure::setup(format!(
            "line {line} of {file} holds a backslash in its key; write the key without escapes"
        )));
    }
    if let Some((first, line)) = properties.repeated_key() {
        return Err(Failure::setup(format!(
            "line {line} of {file} repeats a key given on line {first}; give each key once"
        )));
    }
    Ok(())
}

/// The value of `key`; a missing or empty one is refused naming the key.
fn required(properties: &Properties, key: &str) -> Result<String, Failure> {
    required_in(properties, MANIFEST_FILE, key)
}

/// The value of `key` in the file `file`; a missing or empty one is refused naming the key.
fn required_in(properties: &Properties, file: &str, key: &str) -> Result<String, Failure> {
    properties
        .get(key)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| Failure::setup(format!("{file} has no {key}; add it")))
}

/// `ManifestValidator`'s application id pattern,
/// `[a-zA-Z][a-zA-Z0-9_]*(\.[a-zA-Z][a-zA-Z0-9_]*)+`.
pub(crate) fn is_application_id(id: &str) -> bool {
    let names: Vec<&str> = id.split('.').collect();
    names.len() >= 2
        && names.iter().all(|name| {
            let mut characters = name.chars();
            characters
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic())
                && characters.all(|rest| rest.is_ascii_alphanumeric() || rest == '_')
        })
}

/// An Apple bundle identifier (`CFBundleIdentifier`): two or more names joined by dots, each a
/// letter followed by letters, digits or hyphens. The application id's rule with a hyphen where
/// it has the underscore, which Apple refuses (App IDs cannot hold one).
pub(crate) fn is_bundle_id(id: &str) -> bool {
    let names: Vec<&str> = id.split('.').collect();
    names.len() >= 2
        && names.iter().all(|name| {
            let mut characters = name.chars();
            characters
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic())
                && characters.all(|rest| rest.is_ascii_alphanumeric() || rest == '-')
        })
}

/// `ManifestValidator`'s Gradle path pattern, `(:[A-Za-z0-9_][A-Za-z0-9_.-]*)+`.
fn is_gradle_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix(':') else {
        return false;
    };
    rest.split(':').all(|name| {
        let mut characters = name.chars();
        characters
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric() || first == '_')
            && characters
                .all(|rest| rest.is_ascii_alphanumeric() || matches!(rest, '_' | '.' | '-'))
    })
}
