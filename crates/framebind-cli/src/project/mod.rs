//! Finds the app and reads its settings files: `framebind-app.properties` (Android),
//! `framebind-apple.properties` and `framebind-desktop.properties`. The files an app has say which
//! platforms it is for.
//!
//! The Gradle plugin reads the Android manifest too. This module refuses the lines the plugin
//! refuses (`ManifestLineScan`) and checks the id and the module with its patterns
//! (`ManifestValidator`), since the id reaches `adb` and the module names a folder. No message
//! quotes a value from a file.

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

/// The Android manifest, in the app's root folder.
pub(crate) const MANIFEST_FILE: &str = "framebind-app.properties";

/// The app's Gradle module when the manifest names none.
pub(crate) const DEFAULT_MODULE: &str = ":app";

/// In the Gradle root. Holds `sdk.dir`.
const LOCAL_PROPERTIES_FILE: &str = "local.properties";

const ID_KEY: &str = "app.android.id";
const PROJECT_KEY: &str = "app.android.project";
const MODULE_KEY: &str = "app.android.module";
const WORKSPACE_KEY: &str = "app.rust.workspace";
const SDK_DIR_KEY: &str = "sdk.dir";

/// An app with an Android half.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct App {
    /// The folder of the manifest.
    pub(crate) folder: PathBuf,
    pub(crate) manifest: PathBuf,
    /// The Gradle root, `app.android.project`.
    pub(crate) android_project: PathBuf,
    /// The app's Gradle module, such as `:app`.
    pub(crate) android_module: String,
    /// The Cargo workspace, `app.rust.workspace`.
    pub(crate) rust_workspace: PathBuf,
    pub(crate) android_id: String,
}

/// Where the path of the Android SDK came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SdkSource {
    /// `sdk.dir` in `local.properties`.
    LocalProperties,
    /// The variable `ANDROID_HOME`.
    AndroidHome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sdk {
    /// Absolute. Whether it exists is not checked.
    pub(crate) folder: PathBuf,
    pub(crate) source: SdkSource,
}

/// The nearest folder, from the current one up, that holds one of an app's settings files. `None`
/// outside an app.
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

/// Finds the app from the current folder up and reads the keys the tool needs before Gradle runs.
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
    refuse_line_faults(&properties, MANIFEST_FILE)?;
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

/// The names Windows keeps for devices. No file can have one of them, so an app that uses one could
/// not be checked out there.
const WINDOWS_DEVICE_NAMES: [&str; 24] = [
    "con", "prn", "aux", "nul", "com0", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
    "com8", "com9", "lpt0", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Ignores the case. A name with an extension, which Windows refuses too, is not recognised.
pub(crate) fn is_windows_device_name(name: &str) -> bool {
    WINDOWS_DEVICE_NAMES
        .iter()
        .any(|device| name.eq_ignore_ascii_case(device))
}

/// The refusal of an Android command in an app without an Android half. Says how to build the
/// halves it has.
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

/// The Android SDK: `sdk.dir` in the Gradle root's `local.properties`, else `ANDROID_HOME`. An
/// empty value counts as unset.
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

/// `sdk.dir` in the Gradle root's `local.properties`.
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

/// The folder `app.rust.workspace` names, not tidied.
pub(crate) fn workspace_folder(properties: &Properties, folder: &Path) -> Result<PathBuf, Failure> {
    Ok(folder.join(required(properties, WORKSPACE_KEY)?))
}

/// The whole manifest, for a command that needs more than [`App`] holds.
pub(crate) fn manifest(system: &dyn System, app: &App) -> Result<Properties, Failure> {
    let properties = read_properties(system, &app.manifest, MANIFEST_FILE)?;
    refuse_line_faults(&properties, MANIFEST_FILE)?;
    Ok(properties)
}

/// Reads a properties file. `name` is how a refusal calls it. A byte-order mark is skipped, as in
/// the Gradle plugin.
pub(crate) fn read_properties(
    system: &dyn System,
    path: &Path,
    name: &str,
) -> Result<Properties, Failure> {
    let text = read_text(system, path, name)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    properties::parse(text).map_err(|error| line_failure(name, error))
}

/// Reads a UTF-8 file. `name` is how a refusal calls it.
pub(crate) fn read_text(system: &dyn System, path: &Path, name: &str) -> Result<String, Failure> {
    let bytes = system
        .read(path)
        .map_err(|_| Failure::setup(format!("{name} cannot be read")))?;
    String::from_utf8(bytes)
        .map_err(|_| Failure::setup(format!("{name} is not UTF-8 text; save it as UTF-8")))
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

/// Refuses a repeated key and a key with a backslash, as the Gradle plugin does. What is left has
/// the key the plugin loads.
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

fn required(properties: &Properties, key: &str) -> Result<String, Failure> {
    required_in(properties, MANIFEST_FILE, key)
}

/// The value of `key`, which must be there and not be empty. `file` names the file in the refusal.
fn required_in(properties: &Properties, file: &str, key: &str) -> Result<String, Failure> {
    properties
        .get(key)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| Failure::setup(format!("{file} has no {key}; add it")))
}

/// The application id pattern of `ManifestValidator`.
pub(crate) fn is_application_id(id: &str) -> bool {
    id.contains('.')
        && id
            .split('.')
            .all(|name| is_name(name, |first| first.is_ascii_alphabetic(), "_"))
}

/// An Apple bundle identifier. Like an application id, with hyphens instead of underscores, which
/// Apple refuses.
pub(crate) fn is_bundle_id(id: &str) -> bool {
    id.contains('.')
        && id
            .split('.')
            .all(|name| is_name(name, |first| first.is_ascii_alphabetic(), "-"))
}

/// The Gradle path pattern of `ManifestValidator`, for paths such as `:apps:shell`.
fn is_gradle_path(path: &str) -> bool {
    path.strip_prefix(':').is_some_and(|names| {
        names.split(':').all(|name| {
            is_name(
                name,
                |first| first.is_ascii_alphanumeric() || first == '_',
                "_.-",
            )
        })
    })
}

/// A Cargo package name as the Gradle plugin takes it.
pub(crate) fn is_cargo_package(name: &str) -> bool {
    is_name(name, |first| first.is_ascii_alphabetic(), "_-")
}

/// A dotted Java or Kotlin class name. No `$`, since the class must be a top-level one.
pub(crate) fn is_class_name(name: &str) -> bool {
    name.split('.').all(|part| {
        is_name(
            part,
            |first| first.is_ascii_alphabetic() || first == '_',
            "_",
        )
    })
}

/// Whether `name` starts with a character `is_first` takes, and goes on with ASCII letters, digits
/// and characters of `others`.
fn is_name(name: &str, is_first: fn(char) -> bool, others: &str) -> bool {
    name.starts_with(is_first)
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || others.contains(character))
}
