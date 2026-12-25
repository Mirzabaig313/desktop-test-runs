//! The static library `cargo build` made, read from cargo's own report instead of guessed from a
//! target folder: with `--message-format=json-render-diagnostics` cargo prints one JSON line for
//! each artifact, whose `filenames` hold the library's path wherever the workspace's target
//! folder is (`CARGO_TARGET_DIR`, a `build.target-dir` setting, or the default).
//!
//! Only three fields of a `compiler-artifact` line are read, by their text: no JSON parser is
//! part of the tool. The artifact must be the library target named like `apple.crate` (its
//! dashes as underscores, which is the template's `[lib] name`) with `staticlib` among its crate
//! types. A path that holds a backslash (a JSON escape) or is not absolute is not read.

use std::path::PathBuf;

const ARTIFACT: &str = "\"reason\":\"compiler-artifact\"";
const TARGET: &str = "\"target\":{";
const CRATE_TYPES: &str = "\"crate_types\":[";
const NAME: &str = "\"name\":\"";
const FILENAMES: &str = "\"filenames\":[";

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
pub(super) fn staticlib_in(line: &str, crate_name: &str) -> Option<PathBuf> {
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
