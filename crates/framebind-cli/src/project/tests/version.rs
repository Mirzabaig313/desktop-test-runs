//! The version check: `cargo pkgid`'s three forms, the plugin line, and each mismatch.

use std::path::{Path, PathBuf};

use super::super::version::{check, plugin_version_in, version_from_pkgid};
use crate::exit::{Failure, Outcome};
use crate::pins::FRAMEWORK_VERSION;
use crate::project::App;
use crate::system::fake::{FakeSystem, RunMode};
use crate::system::{Captured, Os};

const CARGO: &str = "/home/me/.cargo/bin/cargo";
const PKGID: [&str; 4] = ["pkgid", "--locked", "--offline", "framebind-android"];

fn app() -> App {
    let folder = PathBuf::from("/work/hello");
    App {
        manifest: folder.join("framebind-app.properties"),
        android_project: folder.join("android"),
        android_module: ":app".to_owned(),
        rust_workspace: folder.join("."),
        android_id: "com.example.hello".to_owned(),
        folder,
    }
}

fn plugin_file(version: &str) -> String {
    format!(
        "plugins {{\n    id(\"com.android.application\") version \"9.5.1\" apply false\n    \
         id(\"dev.framebind.app\") version \"{version}\" apply false\n}}\n"
    )
}

/// A fake whose `cargo pkgid` prints `pkgid` and whose plugin line names `plugin`.
fn fake(pkgid: &str, plugin: &str) -> FakeSystem {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.answer(
        CARGO,
        &PKGID,
        Captured::exited(0, &format!("{pkgid}\n"), ""),
    )
    .file(
        Path::new("/work/hello/android/build.gradle.kts"),
        plugin_file(plugin).as_bytes(),
    );
    fake
}

fn run_check(fake: &FakeSystem) -> Result<(), Failure> {
    check(fake, false, &app(), Path::new(CARGO))
}

fn mismatch(version: &str) -> String {
    format!(
        "this app uses Framebind {version}; this tool is {FRAMEWORK_VERSION}: install the \
         matching tool with cargo install framebind-cli --version {version} --locked"
    )
}

fn assert_setup(result: Result<(), Failure>, message: &str) {
    let failure = result.expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(failure.message(), Some(message));
}

#[test]
fn the_registry_pkgid_form_is_read() {
    assert_eq!(
        version_from_pkgid(
            "registry+https://github.com/rust-lang/crates.io-index#framebind-android@0.1.0"
        ),
        Some("0.1.0")
    );
}

#[test]
fn the_path_pkgid_form_is_read() {
    assert_eq!(
        version_from_pkgid("path+file:///work/framebind/crates/framebind-android#0.1.0"),
        Some("0.1.0")
    );
}

#[test]
fn the_named_path_pkgid_form_is_read() {
    assert_eq!(
        version_from_pkgid("path+file:///work/x#framebind-android@0.1.0-rc.1+build.5"),
        Some("0.1.0-rc.1+build.5")
    );
}

#[test]
fn a_pkgid_of_another_shape_is_not_read() {
    for line in [
        "framebind-android",
        "path+file:///work/x#",
        "path+file:///work/x#framebind-android@",
        "path+file:///work/x#0.1.0; rm -rf ~",
        "path+file:///work/x#v0.1.0",
        &format!("path+file:///x#1.{}", "0".repeat(64)),
    ] {
        assert_eq!(version_from_pkgid(line), None, "{line}");
    }
}

#[test]
fn every_pkgid_form_passes_the_check() {
    for pkgid in [
        format!(
            "registry+https://github.com/rust-lang/crates.io-index#framebind-android@{FRAMEWORK_VERSION}"
        ),
        format!("path+file:///work/framebind/crates/framebind-android#{FRAMEWORK_VERSION}"),
        format!("path+file:///work/x#framebind-android@{FRAMEWORK_VERSION}"),
    ] {
        let fake = fake(&pkgid, FRAMEWORK_VERSION);
        assert_eq!(run_check(&fake), Ok(()), "{pkgid}");
        let recorded = fake.recorded();
        assert_eq!(recorded.len(), 1);
        let (mode, pkgid_run) = &recorded[0];
        assert_eq!(
            *mode,
            RunMode::OutputCaptured,
            "cargo's errors and lock waits reach the terminal"
        );
        assert_eq!(pkgid_run.folder(), Path::new("/work/hello/."));
        assert!(
            pkgid_run
                .variables_set()
                .contains(&("RUSTUP_AUTO_INSTALL".to_owned(), "0".into())),
            "a probe never installs a toolchain"
        );
    }
}

#[test]
fn pkgid_output_ends_with_carriage_returns_on_windows() {
    let mut fake = FakeSystem::new(Os::Windows);
    fake.answer(
        CARGO,
        &PKGID,
        Captured::exited(
            0,
            &format!("path+file:///C:/x#framebind-android@{FRAMEWORK_VERSION}\r\n"),
            "",
        ),
    )
    .file(
        Path::new("/work/hello/android/build.gradle.kts"),
        plugin_file(FRAMEWORK_VERSION)
            .replace('\n', "\r\n")
            .as_bytes(),
    );
    assert_eq!(run_check(&fake), Ok(()));
}

#[test]
fn a_different_crate_version_is_setup() {
    let fake = fake("path+file:///work/x#framebind-android@0.0.9", "0.0.9");
    assert_setup(run_check(&fake), &mismatch("0.0.9"));
}

#[test]
fn a_different_plugin_version_is_setup() {
    let fake = fake("path+file:///work/x#framebind-android@0.2.0", "0.2.0");
    assert_setup(run_check(&fake), &mismatch("0.2.0"));
}

#[test]
fn only_the_plugin_line_differing_names_its_fix() {
    let fake = fake(
        &format!("path+file:///work/x#framebind-android@{FRAMEWORK_VERSION}"),
        "0.2.0",
    );
    assert_setup(
        run_check(&fake),
        &format!(
            "the plugin line in the build.gradle.kts of app.android.project names Framebind \
             0.2.0, while framebind-android is {FRAMEWORK_VERSION}, this tool's version: set \
             the plugin line to version \"{FRAMEWORK_VERSION}\""
        ),
    );
}

#[test]
fn only_the_crate_differing_names_its_fix() {
    let fake = fake(
        "path+file:///work/x#framebind-android@0.0.9",
        FRAMEWORK_VERSION,
    );
    assert_setup(
        run_check(&fake),
        &format!(
            "framebind-android in the app's Rust workspace is 0.0.9, while the plugin line \
             names Framebind {FRAMEWORK_VERSION}, this tool's version: depend on \
             framebind-android {FRAMEWORK_VERSION} and run cargo update -p framebind-android"
        ),
    );
}

#[test]
fn two_other_versions_name_both() {
    let fake = fake("path+file:///work/x#framebind-android@0.0.9", "0.2.0");
    assert_setup(
        run_check(&fake),
        &format!(
            "framebind-android is 0.0.9 and the plugin line names Framebind 0.2.0: give both \
             one version, then install the tool of that version (this tool is \
             {FRAMEWORK_VERSION})"
        ),
    );
}

#[test]
fn a_missing_plugin_line_is_setup() {
    let mut fake = fake(
        &format!("path+file:///work/x#framebind-android@{FRAMEWORK_VERSION}"),
        FRAMEWORK_VERSION,
    );
    let missing = "the build.gradle.kts in the folder app.android.project names has no line \
                   id(\"dev.framebind.app\") version \"<version>\"";
    for text in [
        "plugins {\n    id(\"dev.framebind.app\") apply false\n}\n",
        "plugins {\n    // id(\"dev.framebind.app\") version \"0.1.0\" apply false\n}\n",
        "plugins {\n    id(\"dev.framebind.app\") version \"0.1.0; x\" apply false\n}\n",
        "",
    ] {
        fake.file(
            Path::new("/work/hello/android/build.gradle.kts"),
            text.as_bytes(),
        );
        assert_setup(run_check(&fake), missing);
    }
}

#[test]
fn an_unreadable_gradle_file_is_setup() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.answer(
        CARGO,
        &PKGID,
        Captured::exited(0, &format!("x#framebind-android@{FRAMEWORK_VERSION}\n"), ""),
    );
    assert_setup(
        run_check(&fake),
        "the build.gradle.kts in the folder app.android.project names cannot be read",
    );
}

#[test]
fn the_plugin_line_is_read_in_its_forms() {
    assert_eq!(
        plugin_version_in("id(\"dev.framebind.app\") version \"0.1.0\""),
        Some("0.1.0")
    );
    assert_eq!(
        plugin_version_in("  id(\"dev.framebind.app\")   version   \"0.1.0\" apply false"),
        Some("0.1.0")
    );
    assert_eq!(
        plugin_version_in("id(\"dev.framebind.app\") versions \"0.1.0\""),
        None
    );
    assert_eq!(
        plugin_version_in("id(\"dev.framebind.application\") version \"0.1.0\""),
        None
    );
}

#[test]
fn a_failing_pkgid_is_a_failed_step() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.answer(
        CARGO,
        &PKGID,
        Captured::exited(101, "", "error: the lock file needs to be updated\n"),
    );
    let failure = run_check(&fake).expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(
        failure.message(),
        Some(
            "cargo pkgid framebind-android failed in the folder app.rust.workspace names; \
             its error is above"
        )
    );
}

#[test]
fn an_unreadable_pkgid_is_a_failed_step() {
    for printed in ["", "path+file:///x#framebind-android@0.1.0 && evil"] {
        let fake = fake(printed, FRAMEWORK_VERSION);
        let failure = run_check(&fake).expect_err("refused");
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        let message = failure.message().expect("a sentence");
        assert_eq!(
            message,
            "cargo pkgid framebind-android printed no version this tool reads"
        );
        assert!(!message.contains("evil"));
    }
}

/// The framework's own settings file: the plugin from the included `build-logic`.
const INCLUDED_SETTINGS: &str =
    "pluginManagement {\n    includeBuild(\"build-logic\")\n}\ninclude(\":app\")\n";

/// The included build's file, which declares the plugin.
const PLUGIN_BUILD: &str = "gradlePlugin {\n    plugins {\n        register(\"framebindApp\") {\n            \
                            id = \"dev.framebind.app\"\n        }\n    }\n}\n";

/// A fake whose Gradle root applies the plugin with no version and holds `settings`, with a
/// `build-logic` that declares the plugin, and whose `cargo pkgid` names `crate_version`.
fn fake_with_settings(crate_version: &str, settings: &str) -> FakeSystem {
    let mut fake = fake(
        &format!("path+file:///work/x#framebind-android@{crate_version}"),
        FRAMEWORK_VERSION,
    );
    let root = Path::new("/work/hello/android");
    fake.file(
        &root.join("build.gradle.kts"),
        b"plugins {\n    id(\"dev.framebind.app\") apply false\n}\n",
    )
    .file(&root.join("settings.gradle.kts"), settings.as_bytes())
    .file(
        &root.join("build-logic").join("build.gradle.kts"),
        PLUGIN_BUILD.as_bytes(),
    );
    fake
}

#[test]
fn an_included_plugin_build_passes() {
    let fake = fake_with_settings(FRAMEWORK_VERSION, INCLUDED_SETTINGS);
    assert_eq!(run_check(&fake), Ok(()));
}

#[test]
fn an_included_build_still_compares_the_crate() {
    let fake = fake_with_settings("0.0.9", INCLUDED_SETTINGS);
    assert_setup(run_check(&fake), &mismatch("0.0.9"));
}

#[test]
fn no_version_without_the_include_fails() {
    let settings = "pluginManagement {\n    repositories { gradlePluginPortal() }\n}\n";
    let fake = fake_with_settings(FRAMEWORK_VERSION, settings);
    assert_setup(
        run_check(&fake),
        "the build.gradle.kts in the folder app.android.project names has no line \
         id(\"dev.framebind.app\") version \"<version>\"",
    );
}
