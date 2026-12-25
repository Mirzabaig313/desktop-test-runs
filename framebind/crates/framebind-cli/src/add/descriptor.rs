//! The plugin package's descriptor, `framebind-plugin.properties`: the crate, the folders of its
//! two halves and its Kotlin class. It is outside input, so every key is checked before any of
//! it is used, and a refusal (exit 2) names the key or the line, never a value.
//!
//! The crate and class rules are the Gradle plugin's (`ManifestValidator`'s `CARGO_PACKAGE`
//! and `CLASS_NAME`), so a descriptor `add` takes writes manifest entries the plugin takes. A
//! folder is names joined by `/`, each of ASCII letters, digits, `.`, `-` or `_` and none `.` or
//! `..`: no absolute path, drive, backslash or parent folder, so both halves sit inside the
//! plugin's folder on every system, as far as their names say (a link inside the folder is
//! followed like any folder).

use std::path::Path;

use crate::exit::Failure;
use crate::project::read_properties;
use crate::system::System;

/// The descriptor's file name in the plugin's folder.
const DESCRIPTOR_FILE: &str = "framebind-plugin.properties";

const CRATE_KEY: &str = "plugin.crate";
const RUST_KEY: &str = "plugin.rust";
const ANDROID_KEY: &str = "plugin.android";
const CLASS_KEY: &str = "plugin.class";

/// The four keys a descriptor holds, each once, and no other.
const KEYS: [&str; 4] = [CRATE_KEY, RUST_KEY, ANDROID_KEY, CLASS_KEY];

/// A checked descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Descriptor {
    /// `plugin.crate`: the Rust half's package name, a Cargo package name.
    pub(super) crate_name: String,
    /// `plugin.rust`: the Rust half's folder inside the plugin's folder.
    pub(super) rust: String,
    /// `plugin.android`: the Kotlin half's Gradle module folder inside the plugin's folder.
    pub(super) android: String,
    /// `plugin.class`: the plugin's top-level Kotlin class.
    pub(super) class: String,
}

/// Reads and checks the descriptor in `folder`. A missing or unreadable file is exit 2.
pub(super) fn read(system: &dyn System, folder: &Path) -> Result<Descriptor, Failure> {
    let path = folder.join(DESCRIPTOR_FILE);
    if !system.is_file(&path) {
        return Err(Failure::setup(
            "the plugin's folder has no framebind-plugin.properties; a plugin package holds one",
        ));
    }
    let properties = read_properties(system, &path, DESCRIPTOR_FILE)?;
    check(&properties)
}

/// Checks a descriptor's text, as [`read`] does after reading it.
#[cfg(test)]
pub(super) fn parse(text: &str) -> Result<Descriptor, Failure> {
    let properties = crate::project::properties::parse(text)
        .map_err(|error| Failure::setup(format!("line {} is refused", error.line)))?;
    check(&properties)
}

fn check(properties: &crate::project::properties::Properties) -> Result<Descriptor, Failure> {
    if let Some(line) = properties.escaped_key_line() {
        return Err(Failure::setup(format!(
            "line {line} of {DESCRIPTOR_FILE} holds a backslash in its key; write the key \
             without escapes"
        )));
    }
    if let Some((first, line)) = properties.repeated_key() {
        return Err(Failure::setup(format!(
            "line {line} of {DESCRIPTOR_FILE} repeats a key given on line {first}; give each \
             key once"
        )));
    }
    if let Some((_, _, line)) = properties.entries().find(|(key, _, _)| !KEYS.contains(key)) {
        return Err(Failure::setup(format!(
            "line {line} of {DESCRIPTOR_FILE} holds a key framebind add does not know; the keys \
             are plugin.crate, plugin.rust, plugin.android and plugin.class"
        )));
    }
    let value = |key: &str| {
        properties
            .get(key)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| Failure::setup(format!("{DESCRIPTOR_FILE} has no {key}; add it")))
    };
    let descriptor = Descriptor {
        crate_name: value(CRATE_KEY)?,
        rust: value(RUST_KEY)?,
        android: value(ANDROID_KEY)?,
        class: value(CLASS_KEY)?,
    };
    if !is_cargo_package(&descriptor.crate_name) {
        return Err(Failure::setup(format!(
            "{CRATE_KEY} in {DESCRIPTOR_FILE} is not a Cargo package name (a letter, then \
             letters, digits, - or _)"
        )));
    }
    for (key, folder) in [
        (RUST_KEY, &descriptor.rust),
        (ANDROID_KEY, &descriptor.android),
    ] {
        if !is_inside_folder(folder) {
            return Err(Failure::setup(format!(
                "{key} in {DESCRIPTOR_FILE} is not a folder inside the plugin's folder: write \
                 names joined by /, each of letters, digits, ., - or _, and none of them . or .."
            )));
        }
    }
    if !is_class_name(&descriptor.class) {
        return Err(Failure::setup(format!(
            "{CLASS_KEY} in {DESCRIPTOR_FILE} is not a top-level Java or Kotlin class name \
             (names joined by dots, each a letter or _ followed by letters, digits or _; no $)"
        )));
    }
    if has_reserved_kotlin_name(&descriptor.class) {
        return Err(Failure::setup(format!(
            "{CLASS_KEY} in {DESCRIPTOR_FILE} has a name made only of underscores, which Kotlin \
             reserves"
        )));
    }
    Ok(descriptor)
}

/// `ManifestValidator`'s `CARGO_PACKAGE`, `[A-Za-z][A-Za-z0-9_-]*`.
pub(super) fn is_cargo_package(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && characters.all(|rest| rest.is_ascii_alphanumeric() || matches!(rest, '_' | '-'))
}

/// `ManifestValidator`'s `CLASS_NAME`, `[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)*`: a
/// top-level class, so no `$`.
pub(super) fn is_class_name(name: &str) -> bool {
    name.split('.').all(|part| {
        let mut characters = part.chars();
        characters
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && characters.all(|rest| rest.is_ascii_alphanumeric() || rest == '_')
    })
}

/// Whether a part of dotted name `name` is made only of underscores (`_`, `__`): Kotlin
/// reserves those names, so such a class cannot be written into `FramebindPlugins.kt`, though
/// `CLASS_NAME` takes it.
pub(super) fn has_reserved_kotlin_name(name: &str) -> bool {
    name.split('.')
        .any(|part| !part.is_empty() && part.chars().all(|character| character == '_'))
}

/// Names joined by `/`, each of ASCII letters, digits, `.`, `-` or `_`, and none `.` or `..`.
fn is_inside_folder(path: &str) -> bool {
    path.split('/').all(|name| {
        !name.is_empty()
            && name != "."
            && name != ".."
            && name.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_')
            })
    })
}
