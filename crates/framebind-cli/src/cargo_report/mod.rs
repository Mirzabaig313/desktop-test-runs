//! Reads what `cargo build` and `cargo metadata` print.
//!
//! With `--message-format=json-render-diagnostics` cargo prints a JSON line for each artifact with
//! the path of its file, so the target folder need not be guessed.
//!
//! The few fields needed are found by their text, without a JSON parser. Only absolute paths are
//! read, with no JSON escape other than the doubled backslash of a Windows path.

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
/// Ends the list of a package's targets.
const FEATURES: &str = "],\"features\":";
const PACKAGE_ID: &str = "\"package_id\":\"";

/// A program cargo built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Program {
    pub(crate) path: PathBuf,
    /// Its crate's `Cargo.toml`.
    pub(crate) manifest: PathBuf,
    pub(crate) version: String,
}

/// The text between `key` and the next `"`.
fn text_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let (_, after) = text.split_once(key)?;
    after.split_once('"').map(|(value, _)| value)
}

/// The absolute path after `key`, or `None` when it holds an escape other than a Windows `\\\\`.
fn path_after(text: &str, key: &str) -> Option<PathBuf> {
    let path = text_after(text, key)?;
    if !path.contains('\\') && path.starts_with('/') {
        return Some(path.into());
    }
    // A backslash left after the pairs are gone belongs to another escape.
    let plain = path.replace("\\\\", "/");
    let is_windows = !plain.contains('\\') && is_absolute_entry(Os::Windows, &plain);
    is_windows.then(|| path.replace("\\\\", "\\").into())
}

/// The `Cargo.toml` a `compiler-artifact` line names.
pub(crate) fn manifest_in(line: &str) -> Option<PathBuf> {
    if !line.contains(ARTIFACT) {
        return None;
    }
    path_after(line, MANIFEST)
}

/// The `target` object of a `compiler-artifact` line.
fn target_in(line: &str) -> Option<&str> {
    if !line.contains(ARTIFACT) {
        return None;
    }
    let (_, after_target) = line.split_once(TARGET)?;
    after_target.split_once('}').map(|(target, _)| target)
}

/// Whether a `compiler-artifact` line names the library `name`, with `_` for each `-`.
pub(crate) fn is_library(line: &str, name: &str) -> bool {
    target_in(line).is_some_and(|target| {
        text_after(target, NAME) == Some(name)
            && list_after(target, KIND).is_some_and(|kinds| quoted(kinds).any(|kind| kind == "lib"))
    })
}

/// The program a `compiler-artifact` line names. A build script's program has another kind.
pub(crate) fn program_in(line: &str) -> Option<Program> {
    if !quoted(list_after(target_in(line)?, KIND)?).any(|kind| kind == "bin") {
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
    pub(crate) version: String,
    pub(crate) programs: Vec<String>,
    pub(crate) manifest: PathBuf,
}

/// The package `name` in the output of `cargo metadata --no-deps`.
///
/// A dependency has no version right behind its name, and quotes inside a JSON string are escaped,
/// so neither can match.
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

/// The text of the JSON list that `key` opens.
fn list_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let (_, after) = text.split_once(key)?;
    after.split_once(']').map(|(list, _)| list)
}

/// The strings of a JSON list: the odd pieces of a split on `"`.
fn quoted(list: &str) -> impl Iterator<Item = &str> {
    list.split('"').skip(1).step_by(2)
}

/// The static library of `crate_name` in a `compiler-artifact` line.
pub(crate) fn staticlib_in(line: &str, crate_name: &str) -> Option<PathBuf> {
    let target = target_in(line)?;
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
