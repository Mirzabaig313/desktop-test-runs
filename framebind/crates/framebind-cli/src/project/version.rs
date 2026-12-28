//! Checks that the app uses this tool's version of Framebind. The tool drives only apps of its own
//! version.
//!
//! The crate's version comes from `cargo pkgid`, run with `--locked --offline` so it changes no
//! lock and needs no network. The Gradle plugin's version is in the app's `build.gradle.kts`. An
//! app that takes the plugin from an included build has none there, and only its crate is compared.

use std::path::Path;

use super::workspace::Workspace;
use super::{App, included};
use crate::exit::Failure;
use crate::pins::FRAMEWORK_VERSION;
use crate::system::{System, announce};
use crate::tools::rust_probe;

const ANDROID_CRATE: &str = "framebind-android";

const DESKTOP_CRATE: &str = "framebind-desktop";

const PLUGIN_ID_CALL: &str = "id(\"dev.framebind.app\")";

/// A longer text is no version.
const MAX_VERSION_BYTES: usize = 64;

/// Compares the crate and the Gradle plugin of the Android half with this tool.
pub(crate) fn check(
    system: &dyn System,
    verbose: bool,
    app: &App,
    cargo: &Path,
) -> Result<(), Failure> {
    let crate_found = crate_version(system, verbose, cargo, &app.rust_workspace, None)?;
    match plugin_version_or_included(system, &app.android_project)? {
        PluginVersion::Line(plugin_found) => compare(&crate_found, &plugin_found),
        // The plugin is built from the same tree as the crate.
        PluginVersion::Included => compare(&crate_found, &crate_found),
    }
}

/// Where the plugin's version comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PluginVersion {
    /// The plugin line names it.
    Line(String),
    /// The line has none, and an included build declares the plugin.
    Included,
}

/// Reads the plugin line, or finds the plugin in an included build. Otherwise fails with the error
/// of the plugin line.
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

/// The version of `framebind-android` in `workspace`.
///
/// `toolchain` names the toolchain that answers. Without it the workspace's `rust-toolchain.toml`
/// decides, which can point at any folder of programs.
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

/// Compares the workspace's `framebind-desktop` with this tool.
pub(crate) fn check_desktop(
    system: &dyn System,
    verbose: bool,
    workspace: &Workspace<'_>,
) -> Result<(), Failure> {
    let found = version_of(system, verbose, workspace, DESKTOP_CRATE, None)?;
    compare(&found, &found)
}

/// The version `cargo pkgid` prints for the package `name`.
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

/// The version on the plugin line of `<project>/build.gradle.kts`.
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

/// The version in a package id: `...#name@0.1.0`, or `.../name#0.1.0`.
pub(crate) fn version_from_pkgid(line: &str) -> Option<&str> {
    let (_, fragment) = line.rsplit_once('#')?;
    let version = fragment
        .split_once('@')
        .map_or(fragment, |(_, version)| version);
    is_version(version).then_some(version)
}

/// The version on a line such as `id("dev.framebind.app") version "0.1.0" apply false`.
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

/// Whether `text` looks like a version. Nothing else read from a file or a tool is printed as one.
pub(crate) fn is_version(text: &str) -> bool {
    text.len() <= MAX_VERSION_BYTES
        && text.starts_with(|first: char| first.is_ascii_digit())
        && text.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '+' | '-')
        })
}

/// Refuses versions that are not this tool's and says what to change.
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
