//! The rules for the names `create` takes. A refusal names the rule, never the value.

use std::path::Path;

use crate::exit::Failure;
use crate::pins::MAX_APP_ID_BYTES;
use crate::project::apple::is_label;
use crate::project::desktop::is_app_id;
use crate::project::{is_application_id, is_bundle_id, is_windows_device_name};

const MAX_CRATE_NAME_CHARS: usize = 40;

/// No app's crate may start with it.
const FRAMEWORK_PREFIX: &str = "framebind";

/// Kotlin's hard keywords, and Java's keywords and literals. The id is also the package of the
/// app's activity, which cannot hold one.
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

/// Rust's keywords, and the built-in crates an app's crate would shadow. With `_` for `-`.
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

/// Folders in cargo's build output. cargo refuses a program with one of these names
/// (`is_conflicting_artifact_name` in its `restricted_names.rs`).
const CARGO_FOLDERS: [&str; 4] = ["build", "deps", "examples", "incremental"];

/// The start of the framework's own ids.
const FRAMEWORK_ID: [&str; 2] = ["dev", "framebind"];

/// The start of the placeholder ids, which app stores refuse.
const EXAMPLE_ID: [&str; 2] = ["com", "example"];

/// The app's crate name, from the last part of `folder`. The rules are the same on every system and
/// for every platform, so an app builds on another system and can gain a desktop half later.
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

/// The id of an app that was created without `--id`.
pub(crate) fn default_id(crate_name: &str) -> String {
    format!("com.example.{}", crate_name.replace('-', "_"))
}

/// Checks an application id. It is also the desktop app id and the package of the activity, and
/// each of its names becomes a folder.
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

/// The bundle identifier for application id `id`. Apple allows no underscore.
pub(crate) fn apple_id(id: &str) -> String {
    id.replace('_', "-")
}

/// An id made by [`apple_id`] from a checked application id always passes.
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

/// Whether `id` starts with the two `names`.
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

pub(crate) fn check_label(label: &str) -> Result<(), Failure> {
    if is_label(label) {
        return Ok(());
    }
    Err(Failure::bad_arguments(
        "--name takes 1 to 50 printable ASCII characters with no <, >, &, quote or backslash, \
         not starting with @ or ?, and with no space at either end",
    ))
}
