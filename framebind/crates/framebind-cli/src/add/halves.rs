//! `framebind add <crate>` beside the app's Android half. A crate whose name ends in `-apple` or
//! `-desktop`, a plugin's half, goes to the app's crate of that platform, not to the views crate,
//! and `add` prints the line that registers the half. Any other crate of an app with no Android
//! half goes to the views crate from here.
//!
//! The crates are in `crates/` of the app's Cargo workspace: the folder `app.rust.workspace` names,
//! or the app's own folder when it has no `framebind-app.properties`. The Apple crate is the one
//! `apple.crate` names, and the desktop crate the one `desktop.crate` names. The views crate is
//! `<name>`, from [`AppCrates::name`]. An app with no `framebind-desktop.properties` may have a
//! desktop crate its developer made: `<name>-desktop`. No Android tool or crate version is checked
//! for these. An app's Apple settings are used only with the shell of the tool's own version, as in
//! an Apple build; an app without them has no shell to check.

use std::ffi::OsString;
use std::path::PathBuf;

use super::plugins::{KotlinHalf, PLUGINS, Plugin};
use super::{
    ANDROID_SUFFIX, PLUGIN_HINT, RUST_CRATE_KEY, VIEWS_CRATE, cargo_add, is_cargo_package,
};
use crate::apk::{require_cargo, tidy};
use crate::apple::check_stamp;
use crate::exit::Failure;
use crate::pins::FRAMEWORK_VERSION;
use crate::project::apple::{APPLE_FILE, read_apple};
use crate::project::desktop::{DESKTOP_FILE, read_desktop};
use crate::project::{self, MANIFEST_FILE};
use crate::system::System;

const APPLE_SUFFIX: &str = "-apple";
const DESKTOP_SUFFIX: &str = "-desktop";

/// Printed after the Rust half of a plugin that has no Apple half, in an app that has an Apple crate.
const NO_APPLE_HALF: &str = "The plugin has no half for the iPhone and the Mac: each call answers \
    Unavailable there.\n";

/// A platform whose half of a plugin is a Rust crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Platform {
    Apple,
    Desktop,
}

impl Platform {
    /// The platform whose crate takes the package `name` (`<crate>` or `<crate>@<version>`); none
    /// for a package of the views crate.
    pub(super) fn of(name: &str) -> Option<Self> {
        let (package, _) = split(name);
        if package.ends_with(APPLE_SUFFIX) {
            Some(Self::Apple)
        } else if package.ends_with(DESKTOP_SUFFIX) {
            Some(Self::Desktop)
        } else {
            None
        }
    }

    const fn suffix(self) -> &'static str {
        match self {
            Self::Apple => APPLE_SUFFIX,
            Self::Desktop => DESKTOP_SUFFIX,
        }
    }

    /// The app's crate of the platform, as a message names it.
    const fn crate_name(self) -> &'static str {
        match self {
            Self::Apple => "Apple crate",
            Self::Desktop => "desktop crate",
        }
    }

    /// The macro line the half is registered in.
    const fn macro_name(self) -> &'static str {
        match self {
            Self::Apple => "framebind_apple::app!",
            Self::Desktop => "framebind_desktop::app!",
        }
    }
}

/// The package name of `<crate>[@<version>]` with `-` for each `_`, which cargo takes for the same
/// package, and the `@<version>`, empty for none.
fn split(name: &str) -> (String, &str) {
    let (package, version) = name.split_at(name.find('@').unwrap_or(name.len()));
    (package.replace('_', "-"), version)
}

/// The app's Cargo crates, found from its settings files.
struct AppCrates {
    root: PathBuf,
    /// The folder of the app's Cargo workspace.
    workspace: PathBuf,
    /// The app's name as `create` wrote it into its crates' names: `app.rust.crate` without
    /// `-android`, else `apple.crate` without `-apple`, else `desktop.crate` without `-desktop`;
    /// none when none has its suffix.
    name: Option<String>,
}

impl AppCrates {
    /// The crates of the app from the current folder up; none outside an app.
    fn find(system: &dyn System) -> Result<Option<Self>, Failure> {
        let Some(root) = project::locate(system)? else {
            return Ok(None);
        };
        let mut workspace = root.clone();
        let mut name = None;
        let manifest = root.join(MANIFEST_FILE);
        if system.is_file(&manifest) {
            let properties = project::read_properties(system, &manifest, MANIFEST_FILE)?;
            workspace = tidy(&project::workspace_folder(&properties, &root)?);
            name = properties
                .get(RUST_CRATE_KEY)
                .and_then(|library| library.strip_suffix(ANDROID_SUFFIX))
                .filter(|name| is_cargo_package(name))
                .map(str::to_owned);
        }
        if name.is_none()
            && let Some(settings) = read_apple(system, &root)?
        {
            name = settings
                .crate_name
                .strip_suffix(APPLE_SUFFIX)
                .map(str::to_owned);
        }
        if name.is_none()
            && let Some(settings) = read_desktop(system, &root)?
        {
            name = settings
                .crate_name
                .strip_suffix(DESKTOP_SUFFIX)
                .map(str::to_owned);
        }
        Ok(Some(Self {
            root,
            workspace,
            name,
        }))
    }

    /// The folder of the workspace's crate `name`; none when it has no `Cargo.toml`.
    fn folder(&self, system: &dyn System, name: &str) -> Option<PathBuf> {
        let folder = self.workspace.join("crates").join(name);
        system.is_file(&folder.join("Cargo.toml")).then_some(folder)
    }

    fn apple(&self, system: &dyn System) -> Result<PathBuf, Failure> {
        let Some(settings) = read_apple(system, &self.root)? else {
            return Err(Failure::setup(format!(
                "{APPLE_FILE} is not in this app's folder, so the app has no Apple crate; a crate \
                 whose name ends in -apple is a plugin's Apple half. Add one that is not with \
                 cargo add in the folder of the crate that needs it"
            )));
        };
        check_stamp(system, &self.root)?;
        self.folder(system, &settings.crate_name).ok_or_else(|| {
            Failure::setup(format!(
                "the app's Apple crate has no Cargo.toml: framebind add looks for it in \
                 crates/<apple.crate of {APPLE_FILE}> of the app's Cargo workspace"
            ))
        })
    }

    /// The desktop crate; none in an app that has none.
    fn desktop(&self, system: &dyn System) -> Result<Option<PathBuf>, Failure> {
        if let Some(settings) = read_desktop(system, &self.root)? {
            let folder = self.folder(system, &settings.crate_name).ok_or_else(|| {
                Failure::setup(format!(
                    "the app's desktop crate has no Cargo.toml: framebind add looks for it in \
                     crates/<desktop.crate of {DESKTOP_FILE}> of the app's Cargo workspace"
                ))
            })?;
            return Ok(Some(folder));
        }
        Ok(self
            .name
            .as_ref()
            .and_then(|name| self.folder(system, &format!("{name}{DESKTOP_SUFFIX}"))))
    }

    /// The key, its file and its suffix that name the crates of an app with no Android half: the
    /// Apple settings when the app has them, else the desktop settings.
    fn naming_key(&self, system: &dyn System) -> (&'static str, &'static str, &'static str) {
        if system.is_file(&self.root.join(APPLE_FILE)) {
            ("apple.crate", APPLE_FILE, APPLE_SUFFIX)
        } else {
            ("desktop.crate", DESKTOP_FILE, DESKTOP_SUFFIX)
        }
    }
}

/// Adds the package `name` to the app's crate of `platform` with `cargo add` and returns what to
/// print: the line that registers the half.
pub(super) fn add(
    system: &dyn System,
    verbose: bool,
    platform: Platform,
    name: &str,
    cargo_arguments: &[String],
) -> Result<String, Failure> {
    let app = AppCrates::find(system)?.ok_or_else(|| {
        Failure::setup(
            "no framebind-app.properties, framebind-apple.properties or \
             framebind-desktop.properties in this folder or above; run framebind create <folder> \
             to start an app",
        )
    })?;
    let cargo = require_cargo(system)?;
    let folder = match platform {
        Platform::Apple => app.apple(system)?,
        Platform::Desktop => app.desktop(system)?.ok_or_else(|| {
            Failure::setup(
                "the app has no desktop crate: framebind add looks for it in \
                 crates/<name>-desktop, beside the views crate crates/<name>; it is a binary \
                 crate with one framebind_desktop::app! line, which the README of \
                 framebind-desktop shows. A crate whose name ends in -desktop is a plugin's \
                 desktop half; add one that is not with cargo add in the folder of the crate that \
                 needs it",
            )
        })?,
    };
    let what = platform.crate_name();
    let arguments = arguments(name, cargo_arguments);
    cargo_add(system, verbose, &cargo, (&folder, what), arguments)?;
    Ok(registration(platform, &split(name).0))
}

fn arguments(name: &str, cargo_arguments: &[String]) -> Vec<OsString> {
    let further = cargo_arguments.iter().map(OsString::from);
    std::iter::once(OsString::from(name))
        .chain(further)
        .collect()
}

/// Adds the package `name` to the views crate of an app that has no Android half, and returns what to print; none for any other app, which `add` treats itself.
pub(super) fn add_with_no_android_half(
    system: &dyn System,
    verbose: bool,
    name: &str,
    cargo_arguments: &[String],
) -> Result<Option<String>, Failure> {
    let root = project::locate(system)?;
    if root.is_none_or(|root| system.is_file(&root.join(MANIFEST_FILE))) {
        return Ok(None);
    }
    let Some(app) = AppCrates::find(system)? else {
        return Ok(None);
    };
    let cargo = require_cargo(system)?;
    if system.is_file(&app.root.join(APPLE_FILE)) {
        check_stamp(system, &app.root)?;
    }
    let (key, file, suffix) = app.naming_key(system);
    let views = app.name.as_ref().ok_or_else(|| {
        Failure::setup(format!(
            "{key} in {file} does not end in {suffix}, so framebind add cannot tell the app's views \
             crate; it adds to crates/<name> when {key} is <name>{suffix}"
        ))
    })?;
    let folder = app.folder(system, views).ok_or_else(|| {
        Failure::setup(format!(
            "the app's views crate has no Cargo.toml: framebind add looks for it in \
             crates/<name>, where {key} is <name>{suffix}"
        ))
    })?;
    let arguments = arguments(name, cargo_arguments);
    cargo_add(system, verbose, &cargo, (&folder, VIEWS_CRATE), arguments)?;
    let further = further_halves(system, name)?;
    Ok(Some(format!(
        "Added the package to the app's views crate.\n{further}"
    )))
}

/// What `add` prints once a half is in the platform's crate.
fn registration(platform: Platform, package: &str) -> String {
    let known = package
        .strip_suffix(platform.suffix())
        .and_then(own_plugin)
        .and_then(|plugin| match platform {
            Platform::Apple => plugin.apple.as_ref(),
            Platform::Desktop => plugin.desktop.as_ref(),
        });
    let what = platform.crate_name();
    let macro_name = platform.macro_name();
    let Some(half) = known else {
        return format!(
            "Added the package to the app's {what}. A plugin's half runs once it is registered: \
             add .platform_half(..) to the AppConfig of that crate's {macro_name} line, as the \
             package's README shows.\n"
        );
    };
    format!(
        "Added the plugin's half to the app's {what}. Register it: add this to the AppConfig of \
         that crate's {macro_name} line.\n    .platform_half({})\n{}",
        half.value, half.note
    )
}

/// The plugin of Framebind's whose Rust half is the crate `package`.
fn own_plugin(package: &str) -> Option<&'static Plugin> {
    PLUGINS.iter().find(|plugin| plugin.rust == package)
}

/// What `add` prints once the package `name` is in the views crate of an app with an Android half:
/// for one of Framebind's plugins how the app takes its Kotlin half, else the general hint.
pub(super) fn added_to_android(name: &str) -> String {
    match own_plugin(&split(name).0) {
        Some(plugin) => kotlin_half(plugin.rust, &plugin.kotlin),
        None => PLUGIN_HINT.to_owned(),
    }
}

fn kotlin_half(rust: &str, half: &KotlinHalf) -> String {
    let library = rust.strip_prefix("framebind-").unwrap_or(rust);
    let KotlinHalf {
        class,
        arguments,
        permissions,
        note,
    } = half;
    let keys: String = permissions
        .iter()
        .map(|permission| format!("    permission.{permission} = true\n"))
        .collect();
    let review = if permissions.is_empty() {
        ""
    } else {
        "The permission key is your consent: the build fails without it.\n"
    };
    format!(
        "Added the plugin's Rust half to the app's views crate. An Android app needs its Kotlin \
         half too, which framebind add does not write:\n\
         In the dependencies of the app module's build.gradle.kts:\n    \
         implementation(\"dev.framebind:{library}:{FRAMEWORK_VERSION}\")\n\
         In {MANIFEST_FILE}:\n    \
         plugin.{rust}.module = dev.framebind:{library}\n    \
         plugin.{rust}.class = {class}\n{keys}\
         In the plugins list of MainActivity.kt:\n    \
         {class}{arguments}\n{review}{note}"
    )
}

/// What `add` prints after the Rust half of one of Framebind's plugins: the command for the half of
/// each further platform the app has, at the version asked for, and where the plugin has none for the
/// app's Apple crate, that; empty for any other package.
pub(super) fn further_halves(system: &dyn System, name: &str) -> Result<String, Failure> {
    let (package, version) = split(name);
    let Some(plugin) = own_plugin(&package) else {
        return Ok(String::new());
    };
    let Some(app) = AppCrates::find(system)? else {
        return Ok(String::new());
    };
    let mut platforms = Vec::new();
    let mut missing = "";
    if system.is_file(&app.root.join(APPLE_FILE)) {
        if plugin.apple.is_some() {
            platforms.push(Platform::Apple);
        } else {
            missing = NO_APPLE_HALF;
        }
    }
    // The package is added by now, so settings that cannot be read are no failure here.
    if plugin.desktop.is_some() && matches!(app.desktop(system), Ok(Some(_))) {
        platforms.push(Platform::Desktop);
    }
    // A shell reads some signs of a version requirement (`>`, `*`) as its own.
    let plain = |sign: char| sign.is_ascii_alphanumeric() || "@.=+-".contains(sign);
    let quote = if version.chars().all(plain) { "" } else { "\"" };
    let commands: String = platforms
        .into_iter()
        .map(|platform| {
            format!(
                "The app's {} needs the plugin's half too: framebind add \
                 {quote}{package}{}{version}{quote}\n",
                platform.crate_name(),
                platform.suffix()
            )
        })
        .collect();
    Ok(format!("{commands}{missing}"))
}
