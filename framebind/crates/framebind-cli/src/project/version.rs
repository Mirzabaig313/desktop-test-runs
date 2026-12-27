//! The version check: the app's `framebind-android` and its Gradle plugin line must name this
//! tool's version, since before 1.0 a minor version may break the API and the tool drives only
//! an app of its own version.
//!
//! The crate's version comes from `cargo pkgid framebind-android` in the app's Rust workspace,
//! run with `--locked --offline` so it never rewrites the lock or reaches the network; the
//! plugin's from the `id("dev.framebind.app") version "<v>"` line of the Gradle root's
//! `build.gradle.kts`. An app whose Gradle root takes the plugin from an included build (the
//! framework's own apps, `included::plugin_from_included_build`) applies it with no version,
//! since the plugin is built from that tree; only its crate's version is compared, as doctor's
//! app-version row does. `cargo pkgid` runs with its standard error on the terminal, so its errors
//! and its wait for Cargo's package-cache lock reach the developer as they happen. A version is printed in the mismatch sentence only when it has a
//! version's shape (see [`is_version`]); anything else is refused with a fixed sentence.

use std::path::Path;

use super::workspace::Workspace;
use super::{App, included};
use crate::exit::Failure;
use crate::pins::FRAMEWORK_VERSION;
use crate::system::{System, announce};
use crate::tools::rust_probe;

/// The crate whose version the app's Rust side runs on.
const ANDROID_CRATE: &str = "framebind-android";

/// The crate whose version the app's desktop program runs on.
const DESKTOP_CRATE: &str = "framebind-desktop";

/// The Gradle plugin's id on its `plugins { }` line.
const PLUGIN_ID_CALL: &str = "id(\"dev.framebind.app\")";

/// The longest version the tool reads; a longer one is not a version this tool prints.
const MAX_VERSION_BYTES: usize = 64;

/// Checks that the app's `framebind-android` and Gradle plugin are this tool's version. Both
/// naming another version is exit 2 with the matching `cargo install` line; the two naming
/// different versions is exit 2 naming what to change in the app (no tool fits it); a plugin
/// line that is missing or cannot be read is exit 2 unless the plugin comes from an included
/// build, which compares the crate alone; a failed or unreadable `cargo pkgid` is exit 1.
pub(crate) fn check(
    system: &dyn System,
    verbose: bool,
    app: &App,
    cargo: &Path,
) -> Result<(), Failure> {
    let crate_found = crate_version(system, verbose, cargo, &app.rust_workspace, None)?;
    match plugin_version_or_included(system, &app.android_project)? {
        PluginVersion::Line(plugin_found) => compare(&crate_found, &plugin_found),
        // The included plugin is the tree's own, so it stands at the crate's version and only
        // the crate is compared to the tool.
        PluginVersion::Included => compare(&crate_found, &crate_found),
    }
}

/// Where the app's plugin version comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PluginVersion {
    /// The version on the `id("dev.framebind.app") version "<v>"` line.
    Line(String),
    /// No version on the line, and the Gradle root takes the plugin from an included build
    /// that declares it, so the plugin is that tree's own.
    Included,
}

/// The plugin's version line, else [`PluginVersion::Included`] when the plugin comes from an
/// included build ([`included::plugin_from_included_build`]); else the line's refusal (exit 2).
/// `check` and doctor's app-version row both read the plugin through it.
pub(crate) fn plugin_version_or_included(
    system: &dyn System,
    project: &Path,
) -> Result<PluginVersion, Failure> {
    match plugin_version(system, project) {
        Ok(found) => Ok(PluginVersion::Line(found)),
        Err(_) if included::plugin_from_included_build(system, project) => {
            Ok(PluginVersion::Included)
        }
        Err(failure) => Err(failure),
    }
}

/// The version of `framebind-android` in the workspace at `workspace`, from `cargo pkgid`. On
/// failure cargo's own error has already reached the terminal; the step fails. `toolchain` names the
/// toolchain that answers; without it the workspace's `rust-toolchain.toml` does, which can name a
/// folder of programs. `pkgid` itself runs no program the workspace's cargo settings name, and no
/// alias takes its place.
pub(crate) fn crate_version(
    system: &dyn System,
    verbose: bool,
    cargo: &Path,
    workspace: &Path,
    toolchain: Option<&str>,
) -> Result<String, Failure> {
    let workspace = Workspace {
        cargo,
        folder: workspace,
        place: "the folder app.rust.workspace names",
    };
    version_of(system, verbose, &workspace, ANDROID_CRATE, toolchain)
}

/// Checks that the `framebind-desktop` of the app's workspace is this tool's version: another one is
/// exit 2 with the matching `cargo install` line, a failed or unreadable `cargo pkgid` exit 1.
pub(crate) fn check_desktop(
    system: &dyn System,
    verbose: bool,
    workspace: &Workspace<'_>,
) -> Result<(), Failure> {
    let found = version_of(system, verbose, workspace, DESKTOP_CRATE, None)?;
    compare(&found, &found)
}

/// The version of the package `name` in `workspace`, from `cargo pkgid`.
fn version_of(
    system: &dyn System,
    verbose: bool,
    workspace: &Workspace<'_>,
    name: &str,
    toolchain: Option<&str>,
) -> Result<String, Failure> {
    let mut invocation = rust_probe(system, workspace.cargo, workspace.folder).args([
        "pkgid",
        "--locked",
        "--offline",
        name,
    ]);
    if let Some(toolchain) = toolchain {
        invocation = invocation.set("RUSTUP_TOOLCHAIN", toolchain);
    }
    announce(&invocation, verbose);
    let captured = system
        .capture_output(&invocation)
        .map_err(|_| Failure::step_failed("cargo cannot be run"))?;
    if !captured.status.succeeded() {
        return Err(Failure::step_failed(format!(
            "cargo pkgid {name} failed in {}; its error is above",
            workspace.place
        )));
    }
    captured
        .output_lines()
        .iter()
        .rev()
        .find(|line| !line.trim().is_empty())
        .and_then(|line| version_from_pkgid(line.trim()))
        .map(str::to_owned)
        .ok_or_else(|| {
            Failure::step_failed(format!(
                "cargo pkgid {name} printed no version this tool reads"
            ))
        })
}

/// The plugin's version on the `id("dev.framebind.app") version "<v>"` line of
/// `<project>/build.gradle.kts`.
pub(crate) fn plugin_version(system: &dyn System, project: &Path) -> Result<String, Failure> {
    let bytes = system
        .read(&project.join("build.gradle.kts"))
        .map_err(|_| {
            Failure::setup(
                "the build.gradle.kts in the folder app.android.project names cannot be read",
            )
        })?;
    let text = String::from_utf8_lossy(&bytes);
    text.lines()
        .find_map(plugin_version_in)
        .map(str::to_owned)
        .ok_or_else(|| {
            Failure::setup(
                "the build.gradle.kts in the folder app.android.project names has no line \
                 id(\"dev.framebind.app\") version \"<version>\"",
            )
        })
}

/// The version of a `cargo pkgid` line: the text after the last `#`, and after its `@` when it
/// holds one (`registry+...#framebind-android@0.1.0`, `path+file:///.../framebind-android#0.1.0`,
/// `path+file:///.../x#framebind-android@0.1.0`); none unless it has a version's shape.
pub(crate) fn version_from_pkgid(line: &str) -> Option<&str> {
    let (_, fragment) = line.rsplit_once('#')?;
    let version = fragment
        .split_once('@')
        .map_or(fragment, |(_, version)| version);
    is_version(version).then_some(version)
}

/// The version on a line `id("dev.framebind.app") version "<v>"` (anything may follow, such as
/// `apply false`); none for a comment line, another form, or a value without a version's shape.
pub(crate) fn plugin_version_in(line: &str) -> Option<&str> {
    let line = line.trim();
    if line.starts_with("//") {
        return None;
    }
    let (_, after_id) = line.split_once(PLUGIN_ID_CALL)?;
    let after_keyword = after_id.trim_start().strip_prefix("version")?;
    if !after_keyword.starts_with([' ', '\t']) {
        return None;
    }
    let quoted = after_keyword.trim_start().strip_prefix('"')?;
    let (version, _) = quoted.split_once('"')?;
    is_version(version).then_some(version)
}

/// Whether `text` has a version's shape: 1 to [`MAX_VERSION_BYTES`] characters from
/// `[0-9A-Za-z.+-]`, starting with a digit. Only such a text is printed.
pub(crate) fn is_version(text: &str) -> bool {
    text.len() <= MAX_VERSION_BYTES
        && text.starts_with(|first: char| first.is_ascii_digit())
        && text.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '+' | '-')
        })
}

/// The verdict on the two versions an app names, each of a version's shape.
fn compare(crate_found: &str, plugin_found: &str) -> Result<(), Failure> {
    let tool = FRAMEWORK_VERSION;
    let message = match (crate_found == tool, plugin_found == tool) {
        (true, true) => return Ok(()),
        _ if crate_found == plugin_found => format!(
            "this app uses Framebind {crate_found}; this tool is {tool}: install the matching \
             tool with cargo install framebind-cli --version {crate_found} --locked"
        ),
        (true, false) => format!(
            "the plugin line in the build.gradle.kts of app.android.project names Framebind \
             {plugin_found}, while framebind-android is {tool}, this tool's version: set the \
             plugin line to version \"{tool}\""
        ),
        (false, true) => format!(
            "framebind-android in the app's Rust workspace is {crate_found}, while the plugin \
             line names Framebind {tool}, this tool's version: depend on framebind-android \
             {tool} and run cargo update -p framebind-android"
        ),
        (false, false) => format!(
            "framebind-android is {crate_found} and the plugin line names Framebind \
             {plugin_found}: give both one version, then install the tool of that version \
             (this tool is {tool})"
        ),
    };
    Err(Failure::setup(message))
}
