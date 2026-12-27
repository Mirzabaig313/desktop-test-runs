//! What `cargo build` made, read from cargo's own report instead of guessed from a target folder:
//! with `--message-format=json-render-diagnostics` cargo prints one JSON line for each artifact,
//! which names the file wherever the workspace's target folder is (`CARGO_TARGET_DIR`, a
//! `build.target-dir` setting, or the default). The Apple build reads its static library and the
//! crates of the build from it, a desktop build its program.
//!
//! Before a build, `cargo metadata --no-deps` names the programs of the app's crates
//! ([`package_in`]), for what the Windows build has to link in.
//!
//! Only a few fields of these lines are read, by their text: no JSON parser is part of the tool. A
//! path is read when it is absolute, as macOS and Linux (`/work`) or as Windows (`C:\\work`) has it,
//! and holds no JSON escape but the doubled backslash of a Windows path.

use std::path::PathBuf;

use crate::project::version::{is_version, version_from_pkgid};
use crate::system::Os;
use crate::tools::is_absolute_entry;

#[cfg(test)]
mod tests;

const ARTIFACT: &str = "\"reason\":\"compiler-artifact\"";
const TARGET: &str = "\"target\":{";
const KIND: &str = "\"kind\":[";
const CRATE_TYPES: &str = "\"crate_types\":[";
const NAME: &str = "\"name\":\"";
const FILENAMES: &str = "\"filenames\":[";
const EXECUTABLE: &str = "\"executable\":\"";
const MANIFEST: &str = "\"manifest_path\":\"";
const VERSION: &str = "\"version\":\"";
const TARGETS: &str = "\"targets\":[";
/// What follows the targets of a package.
const FEATURES: &str = "],\"features\":";
const PACKAGE_ID: &str = "\"package_id\":\"";

/// A program cargo built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Program {
    /// The program's file.
    pub(crate) path: PathBuf,
    /// The `Cargo.toml` of its crate.
    pub(crate) manifest: PathBuf,
    /// The crate's version, of a version's shape.
    pub(crate) version: String,
}

/// The text that starts after `key` and ends before the next `"`.
fn text_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let (_, after) = text.split_once(key)?;
    after.split_once('"').map(|(value, _)| value)
}

/// The absolute path that follows `key`; none for one with a JSON escape other than `\\\\` in a
/// Windows path.
fn path_after(text: &str, key: &str) -> Option<PathBuf> {
    let path = text_after(text, key)?;
    if !path.contains('\\') && path.starts_with('/') {
        return Some(path.into());
    }
    // Pairs of backslashes, and none left over once each pair is one.
    let plain = path.replace("\\\\", "/");
    let is_windows = !plain.contains('\\') && is_absolute_entry(Os::Windows, &plain);
    is_windows.then(|| path.replace("\\\\", "\\").into())
}

/// The `Cargo.toml` a `compiler-artifact` line names; none for any other line.
pub(crate) fn manifest_in(line: &str) -> Option<PathBuf> {
    if !line.contains(ARTIFACT) {
        return None;
    }
    path_after(line, MANIFEST)
}

/// The program of a `compiler-artifact` line; none for any other line, and none for the program of
/// a build script, whose kind is `custom-build`.
pub(crate) fn program_in(line: &str) -> Option<Program> {
    if !line.contains(ARTIFACT) {
        return None;
    }
    let (_, after_target) = line.split_once(TARGET)?;
    let (target, _) = after_target.split_once('}')?;
    if !quoted(list_after(target, KIND)?).any(|kind| kind == "bin") {
        return None;
    }
    Some(Program {
        path: path_after(line, EXECUTABLE)?,
        manifest: path_after(line, MANIFEST)?,
        version: version_from_pkgid(text_after(line, PACKAGE_ID)?)?.to_owned(),
    })
}

/// A crate of the app's workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Package {
    /// Its version, of a version's shape.
    pub(crate) version: String,
    /// The names of its programs.
    pub(crate) programs: Vec<String>,
    /// Its `Cargo.toml`.
    pub(crate) manifest: PathBuf,
}

/// The package `name` in the line `cargo metadata --no-deps` prints; none when it is not there whole.
///
/// The key and the name are looked for with the version behind them, which a dependency has not, and
/// with their quotes, which are escaped inside every text of the line.
pub(crate) fn package_in(metadata: &str, name: &str) -> Option<Package> {
    let start = format!("{NAME}{name}\",{VERSION}");
    let (_, after) = metadata.split_once(&start)?;
    let (version, rest) = after.split_once('"')?;
    let (_, after_targets) = rest.split_once(TARGETS)?;
    let (targets, after_targets) = after_targets.split_once(FEATURES)?;
    let programs = targets.split("{\"kind\":[").skip(1).filter_map(|target| {
        let (kinds, rest) = target.split_once(']')?;
        let is_program = quoted(kinds).any(|kind| kind == "bin");
        is_program.then(|| text_after(rest, NAME).map(str::to_owned))?
    });
    Some(Package {
        version: is_version(version).then(|| version.to_owned())?,
        programs: programs.collect(),
        manifest: path_after(after_targets, MANIFEST)?,
    })
}

/// The text between the `[` that ends `key` and the next `]` in `text`.
fn list_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let (_, after) = text.split_once(key)?;
    after.split_once(']').map(|(list, _)| list)
}

/// The quoted strings of a JSON list written on one line: the odd pieces of a split on `"`.
fn quoted(list: &str) -> impl Iterator<Item = &str> {
    list.split('"').skip(1).step_by(2)
}

/// The `.a` path of the `compiler-artifact` line of the static library of `crate_name`; none for
/// any other line.
pub(crate) fn staticlib_in(line: &str, crate_name: &str) -> Option<PathBuf> {
    if !line.contains(ARTIFACT) {
        return None;
    }
    let (_, after_target) = line.split_once(TARGET)?;
    let (target, _) = after_target.split_once('}')?;
    if !quoted(list_after(target, CRATE_TYPES)?).any(|kind| kind == "staticlib") {
        return None;
    }
    let (_, after_name) = target.split_once(NAME)?;
    let (name, _) = after_name.split_once('"')?;
    if name != crate_name.replace('-', "_") {
        return None;
    }
    quoted(list_after(line, FILENAMES)?)
        .find(|path| path.ends_with(".a") && !path.contains('\\') && path.starts_with('/'))
        .map(PathBuf::from)
}
