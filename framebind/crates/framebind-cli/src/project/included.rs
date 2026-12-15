//! Whether an app's Gradle root takes the plugin `dev.framebind.app` from an included build, as
//! the framework's own apps do (`includeBuild("build-logic")` in the `pluginManagement` block of
//! `settings.gradle.kts`). Such an app applies the plugin with no version, since the plugin is
//! built from that tree, so the plugin line holds no version to compare.
//!
//! The settings file is read with a line scan, as the tool parses no Gradle file: `//` comment
//! lines are dropped, the `pluginManagement { }` block is cut out by counting braces, and each
//! `includeBuild("<folder>")` in it is a candidate. A candidate counts only when its own build
//! file declares the plugin (`id = "dev.framebind.app"`, the line of `gradlePlugin { }`), so an
//! included build of something else does not pass. Paths read here are used, never printed.

use std::path::Path;

use crate::system::System;

/// The plugin's id as its own build declares it.
const PLUGIN_ID: &str = "dev.framebind.app";

/// The settings files Gradle reads, in its order.
const SETTINGS_FILES: [&str; 2] = ["settings.gradle.kts", "settings.gradle"];

/// The build files an included build may have.
const BUILD_FILES: [&str; 2] = ["build.gradle.kts", "build.gradle"];

/// The block of the settings file that names where plugins come from.
const PLUGIN_MANAGEMENT: &str = "pluginManagement";

/// Whether the Gradle root of `project` (the folder `app.android.project` names, else its
/// parent: the first whose settings file has a `pluginManagement` block) includes a build that
/// declares `dev.framebind.app`.
pub(crate) fn plugin_from_included_build(system: &dyn System, project: &Path) -> bool {
    let Some((root, block)) = [Some(project), project.parent()]
        .into_iter()
        .flatten()
        .find_map(|root| plugin_management(system, root).map(|block| (root, block)))
    else {
        return false;
    };
    included_builds(&block)
        .into_iter()
        .any(|folder| declares_plugin(system, &root.join(folder)))
}

/// The `pluginManagement` block of the first settings file in `root`; none without the file or
/// the block.
fn plugin_management(system: &dyn System, root: &Path) -> Option<String> {
    let bytes = SETTINGS_FILES
        .iter()
        .find_map(|name| system.read(&root.join(name)).ok())?;
    block_of(&String::from_utf8_lossy(&bytes), PLUGIN_MANAGEMENT)
}

/// The text inside the braces that follow `name` in `text`, with `//` comment lines dropped;
/// none when the name or a closing brace is missing.
pub(crate) fn block_of(text: &str, name: &str) -> Option<String> {
    let code: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    let code = code.join("\n");
    let after_name = &code[code.find(name)? + name.len()..];
    let body = after_name.trim_start().strip_prefix('{')?;
    let mut depth = 1_usize;
    for (index, character) in body.char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(body[..index].to_owned());
                }
            }
            _ => {}
        }
    }
    None
}

/// The folders of each `includeBuild("<folder>")` (or `'<folder>'`) in `block`.
pub(crate) fn included_builds(block: &str) -> Vec<&str> {
    block
        .split("includeBuild(")
        .skip(1)
        .filter_map(|after| {
            let after = after.trim_start();
            let quote = after
                .chars()
                .next()
                .filter(|quote| matches!(quote, '"' | '\''))?;
            let (folder, _) = after[1..].split_once(quote)?;
            (!folder.is_empty()).then_some(folder)
        })
        .collect()
}

/// Whether the build in `folder` declares the plugin: a line `id = "dev.framebind.app"` (or with
/// single quotes) in its build file.
fn declares_plugin(system: &dyn System, folder: &Path) -> bool {
    BUILD_FILES
        .iter()
        .filter_map(|name| system.read(&folder.join(name)).ok())
        .any(|bytes| {
            String::from_utf8_lossy(&bytes)
                .lines()
                .any(is_plugin_id_line)
        })
}

/// `id = "dev.framebind.app"`, `id = 'dev.framebind.app'`, spaces around `=` optional.
pub(crate) fn is_plugin_id_line(line: &str) -> bool {
    let Some(after_id) = line.trim().strip_prefix("id") else {
        return false;
    };
    let Some(value) = after_id.trim_start().strip_prefix('=') else {
        return false;
    };
    let value = value.trim();
    value == format!("\"{PLUGIN_ID}\"") || value == format!("'{PLUGIN_ID}'")
}
