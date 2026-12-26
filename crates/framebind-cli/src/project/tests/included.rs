//! The included-build scan of a Gradle settings file, and its lookup through the fake system.

use std::path::Path;

use crate::project::included::{
    block_of, included_builds, is_plugin_id_line, plugin_from_included_build,
};
use crate::system::Os;
use crate::system::fake::FakeSystem;

/// The framework's own settings file, as `android/settings.gradle.kts` holds it.
const FRAMEWORK_SETTINGS: &str = "pluginManagement {\n    // The framework's build logic { }\n    \
                                  includeBuild(\"build-logic\")\n    repositories {\n        \
                                  google()\n    }\n}\n\nincludeBuild(\"other\")\n";

#[test]
fn the_plugin_management_block_is_cut_out() {
    let block = block_of(FRAMEWORK_SETTINGS, "pluginManagement").expect("a block");
    assert!(block.contains("includeBuild(\"build-logic\")"));
    assert!(block.contains("google()"));
    assert!(!block.contains("other"), "{block}");
}

#[test]
fn an_unclosed_block_reads_as_none() {
    assert_eq!(
        block_of(
            "pluginManagement {\n includeBuild(\"x\")\n",
            "pluginManagement"
        ),
        None
    );
    assert_eq!(
        block_of("rootProject.name = \"x\"\n", "pluginManagement"),
        None
    );
}

#[test]
fn included_builds_read_both_quotes() {
    let block =
        "includeBuild(\"a\")\n includeBuild('../b/c')\n includeBuild(name)\n includeBuild(\"\")";
    assert_eq!(included_builds(block), ["a", "../b/c"]);
}

#[test]
fn the_plugin_id_line_is_exact() {
    for line in [
        "            id = \"dev.framebind.app\"",
        "id='dev.framebind.app'",
    ] {
        assert!(is_plugin_id_line(line), "{line}");
    }
    for line in [
        "id = \"dev.framebind.app.other\"",
        "id(\"dev.framebind.app\")",
        "// id = \"dev.framebind.app\" in a comment",
        "implementationClass = \"dev.framebind.app\"",
    ] {
        assert!(!is_plugin_id_line(line), "{line}");
    }
}

/// A Gradle root at `/repo/android` whose settings file is `settings` and whose
/// `build-logic` build file is `plugin_build`.
fn repo(settings: &str, plugin_build: &str) -> FakeSystem {
    let mut fake = FakeSystem::new(Os::MacOs);
    let root = Path::new("/repo/android");
    fake.file(&root.join("settings.gradle.kts"), settings.as_bytes())
        .file(
            &root.join("build-logic").join("build.gradle.kts"),
            plugin_build.as_bytes(),
        );
    fake
}

const PLUGIN_BUILD: &str = "gradlePlugin {\n    plugins {\n        register(\"framebindApp\") {\n            \
                            id = \"dev.framebind.app\"\n        }\n    }\n}\n";

#[test]
fn an_included_plugin_build_is_found() {
    let fake = repo(FRAMEWORK_SETTINGS, PLUGIN_BUILD);
    assert!(plugin_from_included_build(
        &fake,
        Path::new("/repo/android")
    ));
}

#[test]
fn the_parent_root_is_read_from_a_module() {
    let fake = repo(FRAMEWORK_SETTINGS, PLUGIN_BUILD);
    assert!(plugin_from_included_build(
        &fake,
        Path::new("/repo/android/gallery")
    ));
}

#[test]
fn an_included_build_of_something_else_fails() {
    let fake = repo(FRAMEWORK_SETTINGS, "plugins { `java-library` }\n");
    assert!(!plugin_from_included_build(
        &fake,
        Path::new("/repo/android")
    ));
}

#[test]
fn an_include_outside_plugin_management_fails() {
    let settings = "pluginManagement {\n    repositories { gradlePluginPortal() }\n}\n\
                    includeBuild(\"build-logic\")\n";
    let fake = repo(settings, PLUGIN_BUILD);
    assert!(!plugin_from_included_build(
        &fake,
        Path::new("/repo/android")
    ));
}

#[test]
fn a_commented_include_fails() {
    let settings = "pluginManagement {\n    // includeBuild(\"build-logic\")\n}\n";
    let fake = repo(settings, PLUGIN_BUILD);
    assert!(!plugin_from_included_build(
        &fake,
        Path::new("/repo/android")
    ));
}

#[test]
fn no_settings_file_fails() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.file(
        Path::new("/repo/android/build-logic/build.gradle.kts"),
        PLUGIN_BUILD.as_bytes(),
    );
    assert!(!plugin_from_included_build(
        &fake,
        Path::new("/repo/android")
    ));
}
