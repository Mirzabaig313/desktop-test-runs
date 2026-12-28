//! A plugin package's descriptor, `framebind-plugin.properties`.
//!
//! Every key is checked before any is used, and a refusal names the key or the line, never the
//! value. The crate and class rules match those of the Gradle plugin (`ManifestValidator`). Both
//! folders are relative names without `..`, so they stay inside the package. Links are not looked
//! at here.

use std::path::Path;

use crate::exit::Failure;
use crate::project::{is_cargo_package, is_class_name, read_properties};
use crate::system::System;

const DESCRIPTOR_FILE: &str = "framebind-plugin.properties";

const CRATE_KEY: &str = "plugin.crate";
const RUST_KEY: &str = "plugin.rust";
const ANDROID_KEY: &str = "plugin.android";
const CLASS_KEY: &str = "plugin.class";

const KEYS: [&str; 4] = [CRATE_KEY, RUST_KEY, ANDROID_KEY, CLASS_KEY];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Descriptor {
    /// The Rust half's Cargo package name.
    pub(super) crate_name: String,
    /// The Rust half's folder, relative to the plugin's.
    pub(super) rust: String,
    /// The Gradle module of the Kotlin half, relative to the plugin's folder.
    pub(super) android: String,
    /// The plugin's top-level Kotlin class, with its package.
    pub(super) class: String,
}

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

/// Whether a part of `name` is only underscores. Kotlin reserves such names, though
/// [`is_class_name`] takes them.
pub(super) fn has_reserved_kotlin_name(name: &str) -> bool {
    name.split('.')
        .any(|part| !part.is_empty() && part.chars().all(|character| character == '_'))
}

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
