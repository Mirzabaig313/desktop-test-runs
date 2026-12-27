//! The rules for the names `create` takes: the crate name (the folder's last part), the
//! application id and the launcher label. A refusal is a bad argument (exit 64) and names the
//! rule, never the value given.

use std::path::Path;

use crate::exit::Failure;
use crate::pins::MAX_APP_ID_BYTES;
use crate::project::apple::is_label;
use crate::project::desktop::is_app_id;
use crate::project::{is_application_id, is_bundle_id, is_windows_device_name};

/// The most characters a crate name holds: the first letter and 39 more.
const MAX_CRATE_NAME_CHARS: usize = 40;

/// The framework's own prefix, which no app's crate takes.
const FRAMEWORK_PREFIX: &str = "framebind";

/// The keywords of Kotlin (its hard keywords) and Java (its reserved keywords and its literals
/// `true`, `false` and `null`). The id is also the Kotlin package of the app's activity, and a
/// package name cannot hold one; Kotlin's soft keywords (`data`, `open`) and Java's contextual
/// ones (`record`, `yield`) are names there.
const KEYWORDS: &[&str] = &[
    "abstract",
    "as",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "fun",
    "goto",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "int",
    "interface",
    "is",
    "long",
    "native",
    "new",
    "null",
    "object",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "typealias",
    "typeof",
    "val",
    "var",
    "void",
    "volatile",
    "when",
    "while",
];

/// The names a crate cannot take, in their Rust form (`-` as `_`): Rust 2024's strict and
/// reserved keywords, which cannot be a path (`{{crate_snake}}::app`), and the built-in crates,
/// which an app's crate of that name would shadow. `cargo new` refuses the same names.
const RUST_RESERVED: &[&str] = &[
    "abstract",
    "alloc",
    "as",
    "async",
    "await",
    "become",
    "box",
    "break",
    "const",
    "continue",
    "core",
    "crate",
    "do",
    "dyn",
    "else",
    "enum",
    "extern",
    "false",
    "final",
    "fn",
    "for",
    "gen",
    "if",
    "impl",
    "in",
    "let",
    "loop",
    "macro",
    "match",
    "mod",
    "move",
    "mut",
    "override",
    "priv",
    "proc_macro",
    "pub",
    "ref",
    "return",
    "self",
    "static",
    "std",
    "struct",
    "super",
    "test",
    "trait",
    "true",
    "try",
    "type",
    "typeof",
    "unsafe",
    "unsized",
    "use",
    "virtual",
    "where",
    "while",
    "yield",
];

/// The names cargo refuses for a program, since its build output has a folder of each
/// (`is_conflicting_artifact_name` in cargo's `src/util/restricted_names.rs`, read at 1.99.0). The
/// desktop program is named after the app, and cargo's refusal is of the whole workspace.
const CARGO_FOLDERS: [&str; 4] = ["build", "deps", "examples", "incremental"];

/// The first two names of every id the framework keeps for itself.
const FRAMEWORK_ID: [&str; 2] = ["dev", "framebind"];

/// The first two names of the placeholder ids app stores refuse.
const EXAMPLE_ID: [&str; 2] = ["com", "example"];

/// The app's crate name: the last part of `folder`, a lowercase letter and then at most 39
/// lowercase letters, digits, `-` or `_`, not starting with `framebind`, not a name Windows
/// keeps for a device, not one of [`CARGO_FOLDERS`], and not a Rust keyword or built-in crate's
/// name once each `-` is `_`. An app with no desktop half keeps to the same rule, so it can gain
/// one.
/// The rule is the same on every system, so an app made on one builds on the others.
pub(crate) fn crate_name(folder: &Path) -> Result<String, Failure> {
    let name = folder
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| is_crate_pattern(name))
        .ok_or_else(|| {
            Failure::bad_arguments(
                "the folder's last name is the app's crate name: a lowercase letter, then at \
                 most 39 lowercase letters, digits, - or _",
            )
        })?;
    if name.starts_with(FRAMEWORK_PREFIX) {
        return Err(Failure::bad_arguments(
            "the app's crate name may not start with framebind, the framework's prefix; pick \
             another folder name",
        ));
    }
    if is_windows_device_name(name) {
        return Err(Failure::bad_arguments(
            "the app's crate name is a name Windows keeps for a device (con, prn, aux, nul, com0 \
             to com9, lpt0 to lpt9); pick another folder name",
        ));
    }
    if CARGO_FOLDERS.contains(&name) {
        return Err(Failure::bad_arguments(
            "the app's crate name is one cargo keeps for its build output (build, deps, examples, \
             incremental), and it builds no program of that name; pick another folder name, such \
             as my-app",
        ));
    }
    if RUST_RESERVED.contains(&name.replace('-', "_").as_str()) {
        return Err(Failure::bad_arguments(
            "the app's crate name is a Rust keyword or a built-in crate's name; pick another \
             folder name",
        ));
    }
    Ok(name.to_owned())
}

fn is_crate_pattern(name: &str) -> bool {
    let mut characters = name.chars();
    name.len() <= MAX_CRATE_NAME_CHARS
        && characters
            .next()
            .is_some_and(|first| first.is_ascii_lowercase())
        && characters.all(|rest| {
            rest.is_ascii_lowercase() || rest.is_ascii_digit() || matches!(rest, '-' | '_')
        })
}

/// The id `create` gives an app without `--id`: `com.example.<crate>`, with each `-` as `_`.
pub(crate) fn default_id(crate_name: &str) -> String {
    format!("com.example.{}", crate_name.replace('-', "_"))
}

/// Checks an application id: the Gradle plugin's pattern (`ManifestValidator`), no name that is
/// a Kotlin or Java keyword, no name that is a Windows device name in any case (each name is a
/// folder of the activity's Kotlin package, and holds no dot, so a device name with an
/// extension part cannot be one name), at most [`MAX_APP_ID_BYTES`] long (it is a desktop app's id
/// too), and not under `dev.framebind` in any case.
pub(crate) fn check_id(id: &str) -> Result<(), Failure> {
    if !is_application_id(id) {
        return Err(Failure::bad_arguments(
            "the application id is not one: two or more names joined by dots, each a letter \
             followed by letters, digits or underscores",
        ));
    }
    if !is_app_id(id) {
        return Err(Failure::bad_arguments(format!(
            "the application id is longer than {MAX_APP_ID_BYTES} bytes, the most a Linux app id \
             holds"
        )));
    }
    if id.split('.').any(|name| KEYWORDS.contains(&name)) {
        return Err(Failure::bad_arguments(
            "the application id has a name that is a Kotlin or Java keyword, and the id is also \
             the app's Kotlin package; pass --id with an id whose names are not keywords",
        ));
    }
    if id.split('.').any(is_windows_device_name) {
        return Err(Failure::bad_arguments(
            "the application id has a name Windows keeps for a device (con, prn, aux, nul, com0 \
             to com9, lpt0 to lpt9, in any case), and each name is a folder of the app; pass \
             --id with an id whose names are not device names",
        ));
    }
    if starts_with_names(id, FRAMEWORK_ID, true) {
        return Err(Failure::bad_arguments(
            "the application id is under dev.framebind, the framework's own ids; pass --id with \
             an id of your own",
        ));
    }
    Ok(())
}

/// The bundle identifier of an app whose application id is `id`: the same names with each `_` as
/// `-`, since Apple's identifiers hold no underscore and the application id may.
pub(crate) fn apple_id(id: &str) -> String {
    id.replace('_', "-")
}

/// Checks a bundle identifier against Apple's characters. One made by [`apple_id`] from a checked
/// application id always passes; the check keeps a change to either rule from writing an id
/// Apple refuses.
pub(crate) fn check_bundle_id(id: &str) -> Result<(), Failure> {
    if is_bundle_id(id) {
        return Ok(());
    }
    Err(Failure::bad_arguments(
        "the Apple bundle identifier made from the application id is not one: two or more names \
         joined by dots, each a letter followed by letters, digits or hyphens",
    ))
}

/// Whether `id` is under `com.example`, which app stores refuse.
pub(crate) fn is_example_id(id: &str) -> bool {
    starts_with_names(id, EXAMPLE_ID, false)
}

/// Whether the first two names of `id` are `names`, compared without case when `any_case`.
fn starts_with_names(id: &str, names: [&str; 2], any_case: bool) -> bool {
    let mut parts = id.split('.');
    names.iter().all(|wanted| {
        parts.next().is_some_and(|part| {
            if any_case {
                part.eq_ignore_ascii_case(wanted)
            } else {
                part == *wanted
            }
        })
    })
}

/// Checks a launcher label: 1 to 50 printable ASCII characters, none of `<`, `>`, `&`, a quote
/// or a backslash, no `@` or `?` first (Android reads those as a reference), and no space at
/// either end (Android trims it, and a label of spaces only would show nothing).
pub(crate) fn check_label(label: &str) -> Result<(), Failure> {
    if is_label(label) {
        return Ok(());
    }
    Err(Failure::bad_arguments(
        "--name takes 1 to 50 printable ASCII characters with no <, >, &, quote or backslash, \
         not starting with @ or ?, and with no space at either end",
    ))
}
