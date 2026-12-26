//! The recorded public API of a published crate, shared by the `public_api` test of each: every
//! item an app can reach, with its signature, compared with a list checked in under
//! `docs/public-api/`. Adding, removing, renaming or changing one fails the test, so the API
//! changes only on purpose.
//!
//! **What a list holds.** One line for each item, `path: signature`, sorted by the path an app
//! writes. The signature is the source text from `pub` to the closing `{` or `;` with its spaces
//! joined, after the item's `cfg`s, derives, `#[non_exhaustive]` and `#[repr]`. A line of their own
//! have the public fields with their types, the variants, the methods, constants and types of a
//! trait or a public type, and each `impl` of a trait for a public type. A constant has its value
//! where that is made of plain literals. ` { .. }` ends a struct that has private fields and a
//! trait's method that has a body. An exported macro is listed with the patterns it takes.
//!
//! **What it follows.** The scan (`lexer`, `parser`, `reach`) reads the sources as text from
//! `src/lib.rs`: `mod` files, inline modules and the arms of `cfg_select!`, and `use` paths, so an
//! item in a private module is listed only where a `pub use` exports it. An item with several
//! public paths is listed at the shortest, and at the others as `pub use crate::...`. Items under a
//! `cfg` that only a test or cargo-fuzz meets are left out (D-TEST-11). Every other `cfg` is
//! printed and none is decided, so a list is the same on every host and with every feature.
//!
//! **What it keeps apart.** A list ends with the names outside the version promise (what is promised:
//! `framebind-core`'s crate doc): those of a crate that says so for all but a few of its names
//! ([`PROMISED_ONLY`]), and each item with a doc line that links to the statement (a line with
//! `[outside the version promise](`, which the scan reads); then hidden items.
//!
//! **Its limits.** It does not compile the crate, so it does not see: an item that a macro of the
//! crate writes (`tuple_children!` in `framebind-widgets` writes `impl`s of `Children`), a trait
//! such as `Send` that a type gains or loses through a private field, and what a changed type of
//! another crate does to a signature that names it. A re-exported item of another crate is one
//! `pub use` line here; its signature is in that crate's list.
//!
//! To accept a change, regenerate the list and review its diff; AGENTS.md, "Regenerate public-API
//! lists", has the command for every crate:
//!
//! ```sh
//! UPDATE_PUBLIC_API=1 cargo test -p <crate> --test public_api
//! ```

mod attributes;
mod lexer;
mod parser;
mod reach;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use attributes::Standing;
use reach::Entry;

/// The crates that promise some of their names only, or none, as their crate docs say, with those
/// names; what belongs to a name (its methods, fields and `impl`s) goes with it.
const PROMISED_ONLY: [(&str, &[&str]); 5] = [
    (
        "framebind-host",
        &[
            "AppConfig",
            "ZeroOnFree",
            "ZeroOnFreeChoice",
            "app_config::CLOSED_EXIT_CODE",
            "app_config::START_REFUSED_EXIT_CODE",
            "app_config::UNSUPPORTED_PLATFORM_EXIT_CODE",
            "app_config::WindowIdentity",
        ],
    ),
    (
        "framebind-apple",
        &[
            "AppConfig",
            "BackendPreference",
            "RendererConfig",
            "RendererStage",
            "StageChoice",
            "ZeroOnFree",
            "ZeroOnFreeChoice",
            "app!",
        ],
    ),
    ("framebind-portal", &[]),
    (
        "framebind-render",
        &[
            "color::Rgba",
            "cost::ClassCost",
            "cost::FrameCost",
            "cost::GlassCost",
            "renderer_config::BackendPreference",
            "renderer_config::RendererConfig",
            "renderer_config::RendererStage",
            "renderer_config::StageChoice",
            "report::FrameReport",
        ],
    ),
    (
        "framebind-text",
        &[
            "CaretMotion",
            "DEFAULT_MAX_LEN_BYTES",
            "EditBuffer",
            "IconData",
            "IconProblem",
            "LockedMemory",
            "TextStyle",
            "locked_memory",
        ],
    ),
];

/// The parts of a list, in order: the mark a message puts before a line of the part, and the
/// part's heading.
const PARTS: [(&str, &str); 4] = [
    ("", ""),
    (
        "(own crates) ",
        "# For Framebind's own crates, outside the version promise.",
    ),
    (
        "(no path) ",
        "# Named by a signature above, with no public path of its own.",
    ),
    (
        "(hidden) ",
        "# Hidden, outside the version promise: `#[doc(hidden)]` or a name that starts with `__`.",
    ),
];

/// Names of Framebind's own lab that do not have the word in them.
const LAB_NAMES: [&str; 7] = [
    "IdentityCheck",
    "RetentionCheck",
    "PartialRedraw",
    "PictureSrgbTexture",
    "replay_",
    "REPLAY_",
    "damage_pixels",
];

/// The lines of `list` that name a part of Framebind's own lab and not the switch it is behind: the
/// Cargo feature `lab`, or the compiler flag `framebind_lab` for what weakens security. An app gets
/// neither, so a line here is lab code in an app. The `codes` are the numbers of a C header.
fn unmarked_lab_lines(list: &str) -> Vec<&str> {
    list.lines()
        .filter(|line| !line.starts_with('#') && !line.starts_with("codes::"))
        .filter(|line| !line.contains("feature = \"lab\"") && !line.contains("framebind_lab"))
        .filter(|line| {
            let words = line.split(|c: char| !c.is_alphanumeric());
            let has_the_word = words.into_iter().any(|word| {
                let rest = word.strip_prefix("Lab").unwrap_or("-");
                matches!(word, "lab" | "Lab" | "LAB") || rest.starts_with(char::is_uppercase)
            });
            has_the_word || LAB_NAMES.iter().any(|name| line.contains(name))
        })
        .collect()
}

/// Checks the crate at `manifest_dir` against `docs/public-api/<name>.txt`, or rewrites that
/// file when `UPDATE_PUBLIC_API` is set.
pub fn check(manifest_dir: &str, name: &str) {
    let root = Path::new(manifest_dir);
    let list = lists_folder(root).join(format!("{name}.txt"));
    let found = record(root, name);
    let lab = unmarked_lab_lines(&found);
    assert!(lab.is_empty(), "{name}: lab items in an app: {lab:#?}");
    if std::env::var_os("UPDATE_PUBLIC_API").is_some() {
        fs::write(&list, &found).expect("write the public API list");
        return;
    }
    let recorded = fs::read_to_string(&list)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    if let Some(message) = difference(name, &recorded, &found) {
        panic!("{message}");
    }
}

/// The `docs/public-api` folder in the nearest ancestor of `root` that holds it, so a crate at any
/// depth of the workspace (`crates/<name>`, `plugins/<name>/rust`) finds the workspace's folder.
/// The walk ends at the workspace root, the first folder that holds `Cargo.lock`, so it never
/// reaches a folder outside the workspace.
fn lists_folder(root: &Path) -> PathBuf {
    for dir in root.ancestors() {
        let lists = dir.join("docs/public-api");
        if lists.is_dir() {
            return lists;
        }
        if dir.join("Cargo.lock").is_file() {
            break;
        }
    }
    panic!("an ancestor of the crate, up to the workspace root, holds docs/public-api");
}

/// The list of the crate in the folder `root`.
pub fn record(root: &Path, name: &str) -> String {
    let modules = parser::modules(&root.join("src/lib.rs"));
    let mut parts: [BTreeSet<String>; PARTS.len()] = Default::default();
    for entry in reach::entries(&modules) {
        parts[part(name, &entry)].insert(format!("{}: {}", entry.path, entry.text));
    }
    let mut out = format!(
        "# The public API of {name}: one item per line, `path: signature`. A changed or removed\n\
         # line breaks apps; how to read the lines: crates/framebind-core/tests/surface/mod.rs.\n\
         # Generated by `UPDATE_PUBLIC_API=1 cargo test -p {name} --test public_api`.\n\
         # Do not edit by hand.\n"
    );
    for (lines, (_, heading)) in parts.iter().zip(PARTS) {
        if !lines.is_empty() && !heading.is_empty() {
            writeln!(out, "\n{heading}").expect("write to a string");
        }
        for line in lines {
            writeln!(out, "{line}").expect("write to a string");
        }
    }
    out
}

/// Which of [`PARTS`] an entry is in.
fn part(name: &str, entry: &Entry) -> usize {
    let promised = PROMISED_ONLY
        .iter()
        .find(|(partly, _)| *partly == name)
        .is_none_or(|(_, names)| names.iter().any(|name| belongs_to(&entry.path, name)));
    match entry.standing {
        Standing::Hidden => 3,
        Standing::Outside => 1,
        Standing::Promised if !promised => 1,
        Standing::Promised if !entry.has_path => 2,
        Standing::Promised => 0,
    }
}

/// Whether `path` is the item `name` or a member of it.
fn belongs_to(path: &str, name: &str) -> bool {
    path.strip_prefix(name)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '.']))
}

/// The lines of a list, each with the mark of its part.
fn lines(list: &str) -> BTreeSet<String> {
    let mut mark = "";
    let mut out = BTreeSet::new();
    for line in list.lines().filter(|l| !l.is_empty()) {
        if let Some((found, _)) = PARTS.iter().find(|(_, heading)| *heading == line) {
            mark = found;
        } else if !line.starts_with('#') {
            out.insert(format!("{mark}{line}"));
        }
    }
    out
}

/// What to tell a reader whose change made the API differ from its record, or `None` when it
/// does not differ.
fn difference(name: &str, recorded: &str, found: &str) -> Option<String> {
    if recorded == found {
        return None;
    }
    let (old, new) = (lines(recorded), lines(found));
    let mut gone = by_path(old.difference(&new));
    let mut added = by_path(new.difference(&old));
    let mut text = format!("the public API of {name} differs from its record.\n");
    let both: Vec<&str> = gone
        .keys()
        .copied()
        .filter(|path| added.contains_key(path))
        .collect();
    for path in both {
        let was = gone.remove(path).unwrap_or_default().join("\n            ");
        let is = added
            .remove(path)
            .unwrap_or_default()
            .join("\n            ");
        writeln!(
            text,
            "  changed: {path}\n    recorded: {was}\n    now:      {is}"
        )
        .expect("write to a string");
    }
    for (word, items) in [("removed", gone), ("added", added)] {
        for (path, signature) in items
            .iter()
            .flat_map(|(p, s)| s.iter().map(move |s| (p, s)))
        {
            writeln!(text, "  {word}: {path}: {signature}").expect("write to a string");
        }
    }
    if old == new {
        text.push_str("  the items are the same: only the list's notes or order differ.\n");
    }
    write!(
        text,
        "Not on purpose? Put the code back: a changed or removed line breaks apps, and a patch \
         version never does.\n\
         On purpose? Run `UPDATE_PUBLIC_API=1 cargo test -p {name} --test public_api`, review the \
         diff of docs/public-api/{name}.txt and commit it with the change. For a changed or \
         removed line, say in CHANGELOG.md how an app moves to the new form."
    )
    .expect("write to a string");
    Some(text)
}

/// Lines of a list by their path, which ends at the first `: `.
fn by_path<'a>(lines: impl Iterator<Item = &'a String>) -> BTreeMap<&'a str, Vec<&'a str>> {
    let mut out: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for line in lines {
        let (path, signature) = line.split_once(": ").unwrap_or((line, ""));
        out.entry(path).or_default().push(signature);
    }
    out
}

#[cfg(test)]
mod tests;
