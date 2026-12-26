//! `add` through the fake system, on an app made of the template's own files: both forms, the
//! check-then-write order, and each refusal leaving every file as it was.

mod descriptor;
mod halves;
mod markers;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{PERMISSIONS_NOTE, PLUGIN_ADDED, PLUGIN_HINT, add, relative};
use crate::arguments::AddOptions;
use crate::create::{Values, fill};
use crate::exit::{Failure, Outcome};
use crate::pins::FRAMEWORK_VERSION;
use crate::project::properties;
use crate::system::fake::{FakeSystem, RunMode};
use crate::system::{Captured, Os, System};

const PKGID: [&str; 4] = ["pkgid", "--locked", "--offline", "framebind-android"];
const CLASS: &str = "org.example.starrating.StarRatingPlugin";
const DESCRIPTOR: &str = "plugin.crate = star-rating\nplugin.rust = rust\n\
                          plugin.android = android\nplugin.class = org.example.starrating.StarRatingPlugin\n";

/// A template file as `framebind create hello --name hello` fills it for every platform.
fn template(text: &str) -> String {
    let values = Values::new("hello", "com.example.hello", "hello");
    fill("the add test's template", text, &values).expect("the template fills")
}

/// An app at `/work/hello`, the current folder, written from the template's own files, with
/// its lock, its fetched crates and cargo; a plugin package at `/work/plugins/star-rating`.
struct Project {
    fake: FakeSystem,
    app: PathBuf,
    plugin: PathBuf,
    cargo: String,
}

impl Project {
    fn new() -> Self {
        let app = PathBuf::from("/work/hello");
        let plugin = PathBuf::from("/work/plugins/star-rating");
        let android = app.join("android");
        let mut fake = FakeSystem::new(Os::MacOs);
        fake.current_folder("/work/hello")
            .variable("PATH", "/usr/local/bin")
            .executable(Path::new("/usr/local/bin/cargo"))
            .file(
                &app.join("framebind-app.properties"),
                template(include_str!(
                    "../../create/templates/framebind-app.properties"
                ))
                .as_bytes(),
            )
            .file(&app.join("Cargo.toml"), b"[workspace]\n")
            .file(&app.join("Cargo.lock"), b"")
            .file(&app.join("crates/hello/Cargo.toml"), b"[package]\n")
            .file(&app.join("crates/hello-android/Cargo.toml"), b"[package]\n")
            .file(
                &android.join("settings.gradle.kts"),
                template(include_str!(
                    "../../create/templates/android/settings.gradle.kts"
                ))
                .as_bytes(),
            )
            .file(
                &android.join("build.gradle.kts"),
                template(include_str!(
                    "../../create/templates/android/build.gradle.kts"
                ))
                .as_bytes(),
            )
            .file(
                &android.join("app/build.gradle.kts"),
                template(include_str!(
                    "../../create/templates/android/app/build.gradle.kts"
                ))
                .as_bytes(),
            )
            .file(
                &android.join("app/src/main/java/com/example/hello/FramebindPlugins.kt"),
                template(include_str!(
                    "../../create/templates/android/app/src/main/java/FramebindPlugins.kt"
                ))
                .as_bytes(),
            )
            .file(
                &plugin.join("framebind-plugin.properties"),
                DESCRIPTOR.as_bytes(),
            )
            .file(&plugin.join("rust/Cargo.toml"), b"[package]\n")
            .file(&plugin.join("android/build.gradle.kts"), b"plugins {}\n");
        let cargo = "/usr/local/bin/cargo".to_owned();
        let pkgid = format!("path+file:///x#framebind-android@{FRAMEWORK_VERSION}\n");
        fake.answer(&cargo, &["fetch", "--locked"], ok())
            .answer(&cargo, &PKGID, Captured::exited(0, &pkgid, ""))
            .answer(
                &cargo,
                &["add", "--path", "/work/plugins/star-rating/rust"],
                ok(),
            );
        Self {
            fake,
            app,
            plugin,
            cargo,
        }
    }

    fn kotlin_path(&self) -> PathBuf {
        self.app
            .join("android/app/src/main/java/com/example/hello/FramebindPlugins.kt")
    }

    fn text(&self, relative: &str) -> String {
        let bytes = self
            .fake
            .read(&self.app.join(relative))
            .unwrap_or_else(|_| panic!("{relative} is there"));
        String::from_utf8(bytes).expect("UTF-8")
    }

    /// Every file's bytes, to compare before and after a refused run.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        self.fake
            .file_paths()
            .into_iter()
            .map(|path| {
                let bytes = self.fake.read(&path).expect("listed");
                (path, bytes)
            })
            .collect()
    }

    fn add_plugin(&self) -> Result<String, Failure> {
        self.run(&AddOptions::Plugin {
            folder: PathBuf::from("../plugins/star-rating"),
        })
    }

    fn run(&self, options: &AddOptions) -> Result<String, Failure> {
        let mut printed = String::new();
        let mut print = |text: &str| {
            printed.push_str(text);
            Ok(())
        };
        add(options, false, &self.fake, &mut print)?;
        Ok(printed)
    }

    /// Each run as its folder and its arguments.
    fn runs(&self) -> Vec<(String, Vec<String>)> {
        self.fake
            .invocations()
            .iter()
            .map(|invocation| {
                let arguments = invocation
                    .arguments()
                    .iter()
                    .map(|argument| argument.to_string_lossy().into_owned())
                    .collect();
                (invocation.folder().display().to_string(), arguments)
            })
            .collect()
    }

    /// Adds plugin entries for `crates`, as earlier runs of `add` would have.
    fn with_plugins(&mut self, crates: &[(&str, &str)]) {
        let mut manifest = self.text("framebind-app.properties");
        for (name, class) in crates {
            manifest.push_str(&format!(
                "plugin.{name}.module = :plugin-{name}\nplugin.{name}.class = {class}\n"
            ));
        }
        let path = self.app.join("framebind-app.properties");
        self.fake.file(&path, manifest.as_bytes());
    }
}

fn ok() -> Captured {
    Captured::exited(0, "", "")
}

fn assert_refused(result: Result<String, Failure>, outcome: Outcome, message: &str) {
    let failure = result.expect_err("refused");
    assert_eq!(failure.outcome(), outcome);
    assert_eq!(failure.message(), Some(message));
}

#[test]
fn a_plugin_add_rewrites_the_four_files() {
    let project = Project::new();
    let before = project.files();
    let printed = project.add_plugin().expect("added");
    assert_eq!(printed, format!("{PLUGIN_ADDED}{PERMISSIONS_NOTE}"));
    let settings = template(include_str!(
        "../../create/templates/android/settings.gradle.kts"
    ));
    assert_eq!(
        project.text("android/settings.gradle.kts"),
        settings.replace(
            "// framebind add: plugins end",
            "include(\":plugin-star-rating\")\nproject(\":plugin-star-rating\").projectDir = \
             file(\"../../plugins/star-rating/android\")\n// framebind add: plugins end"
        )
    );
    let module = template(include_str!(
        "../../create/templates/android/app/build.gradle.kts"
    ));
    assert_eq!(
        project.text("android/app/build.gradle.kts"),
        module.replace(
            "    // framebind add: plugins end",
            "    implementation(project(\":plugin-star-rating\"))\n    \
             // framebind add: plugins end"
        )
    );
    let manifest = template(include_str!(
        "../../create/templates/framebind-app.properties"
    ));
    assert_eq!(
        project.text("framebind-app.properties"),
        format!(
            "{manifest}plugin.star-rating.module = :plugin-star-rating\n\
             plugin.star-rating.class = {CLASS}\n"
        )
    );
    assert_eq!(
        project.text("android/app/src/main/java/com/example/hello/FramebindPlugins.kt"),
        format!(
            "// Written by framebind add; edit with framebind add.\npackage com.example.hello\n\n\
             import dev.framebind.host.plugin.Plugin\n\n\
             /** The app's plugins, which `framebind add --plugin` lists; `MainActivity` passes \
             them on. */\nfun framebindPlugins(): List<Plugin> = listOf(\n    {CLASS}(),\n)\n"
        )
    );
    let changed: Vec<PathBuf> = project
        .files()
        .into_iter()
        .filter(|(path, bytes)| before.get(path) != Some(bytes))
        .map(|(path, _)| path)
        .collect();
    assert_eq!(changed.len(), 4, "{changed:?}");
    assert_eq!(
        project.runs(),
        [
            (
                "/work/hello".to_owned(),
                vec!["fetch".to_owned(), "--locked".to_owned()]
            ),
            ("/work/hello".to_owned(), PKGID.map(str::to_owned).to_vec()),
            (
                "/work/hello/crates/hello".to_owned(),
                ["add", "--path", "/work/plugins/star-rating/rust"]
                    .map(str::to_owned)
                    .to_vec()
            ),
        ]
    );
}

#[test]
fn a_second_add_of_one_plugin_is_refused() {
    let project = Project::new();
    project.add_plugin().expect("the first add");
    let after_first = project.files();
    let runs = project.fake.invocations().len();
    assert_refused(
        project.add_plugin(),
        Outcome::Setup,
        "framebind-app.properties already has an entry for the crate plugin.crate names; \
         framebind add adds a plugin once",
    );
    assert_eq!(project.files(), after_first);
    assert_eq!(project.fake.invocations().len(), runs, "no tool ran");
}

#[test]
fn the_kotlin_list_is_sorted_by_crate() {
    let mut project = Project::new();
    project.with_plugins(&[
        ("zeta", "org.example.zeta.ZetaPlugin"),
        ("alpha", "org.example.alpha.AlphaPlugin"),
    ]);
    project.add_plugin().expect("added");
    let kotlin =
        String::from_utf8(project.fake.read(&project.kotlin_path()).expect("read")).expect("UTF-8");
    assert!(
        kotlin.ends_with(&format!(
            "listOf(\n    org.example.alpha.AlphaPlugin(),\n    {CLASS}(),\n    \
             org.example.zeta.ZetaPlugin(),\n)\n"
        )),
        "{kotlin}"
    );
}

#[test]
fn a_kotlin_keyword_in_a_name_is_quoted() {
    let mut project = Project::new();
    project.with_plugins(&[("alpha", "org.example.in.object.AlphaPlugin")]);
    project.add_plugin().expect("added");
    let kotlin =
        String::from_utf8(project.fake.read(&project.kotlin_path()).expect("read")).expect("UTF-8");
    assert!(
        kotlin.contains("    org.example.`in`.`object`.AlphaPlugin(),\n"),
        "{kotlin}"
    );
}

#[test]
fn no_permission_key_is_written() {
    let project = Project::new();
    let printed = project.add_plugin().expect("added");
    let manifest = properties::parse(&project.text("framebind-app.properties")).expect("parsed");
    assert!(
        manifest
            .entries()
            .all(|(key, _, _)| !key.starts_with("permission.")),
        "a permission key"
    );
    assert!(printed.contains("checkPermissions"), "{printed}");
    assert!(PERMISSIONS_NOTE.contains("permission.<full name> = true"));
}

#[test]
fn a_rust_package_is_added_in_views_crate() {
    let mut project = Project::new();
    let lock = project.app.join("Cargo.lock");
    project.fake.remove(&lock);
    let cargo = project.cargo.clone();
    project
        .fake
        .answer(&cargo, &["generate-lockfile"], ok())
        .answer(&cargo, &["add", "serde", "--features", "derive"], ok());
    let printed = project
        .run(&AddOptions::Crate {
            name: "serde".to_owned(),
            cargo_arguments: vec!["--features".to_owned(), "derive".to_owned()],
        })
        .expect("added");
    assert_eq!(printed, PLUGIN_HINT);
    let recorded = project.fake.recorded();
    let (mode, _) = recorded.last().expect("cargo add ran");
    assert_eq!(
        *mode,
        RunMode::Streamed,
        "cargo add's output reaches the terminal"
    );
    assert_eq!(
        project.runs(),
        [
            (
                "/work/hello".to_owned(),
                vec!["generate-lockfile".to_owned()]
            ),
            (
                "/work/hello".to_owned(),
                vec!["fetch".to_owned(), "--locked".to_owned()]
            ),
            ("/work/hello".to_owned(), PKGID.map(str::to_owned).to_vec()),
            (
                "/work/hello/crates/hello".to_owned(),
                ["add", "serde", "--features", "derive"]
                    .map(str::to_owned)
                    .to_vec()
            ),
        ]
    );
}

#[test]
fn a_failed_cargo_add_writes_no_file() {
    let mut project = Project::new();
    let cargo = project.cargo.clone();
    project.fake.replace_answer(
        &cargo,
        &["add", "--path", "/work/plugins/star-rating/rust"],
        Captured::exited(101, "", "error\n"),
    );
    let before = project.files();
    assert_refused(
        project.add_plugin(),
        Outcome::StepFailed,
        "cargo add failed in the app's views crate; its error is above",
    );
    assert_eq!(project.files(), before);
}

#[test]
fn a_failed_write_keeps_that_files_bytes() {
    let mut project = Project::new();
    let manifest = project.app.join("framebind-app.properties");
    project.fake.refuse_replace(&manifest);
    let before = project.fake.read(&manifest).expect("read");
    assert_refused(
        project.add_plugin(),
        Outcome::StepFailed,
        "framebind-app.properties cannot be written; it is left as it was. The files before \
         it are written: run the same framebind add again to finish",
    );
    assert_eq!(project.fake.read(&manifest).expect("read"), before);
}

/// A run stopped at its last write leaves the Gradle and Kotlin files written; a second run on
/// those files adds no line twice and ends where one clean run ends.
#[test]
fn a_repeated_run_finishes_a_stopped_add() {
    let mut stopped = Project::new();
    let manifest = stopped.app.join("framebind-app.properties");
    stopped.fake.refuse_replace(&manifest);
    stopped
        .add_plugin()
        .expect_err("the manifest write is refused");
    let mut repeated = Project::new();
    for (path, bytes) in stopped.files() {
        if path.starts_with("/work") {
            repeated.fake.file(&path, &bytes);
        }
    }
    repeated.add_plugin().expect("the repeated run");
    let clean = Project::new();
    clean.add_plugin().expect("one clean run");
    assert_eq!(repeated.files(), clean.files());
}

#[test]
fn a_manifest_without_a_final_newline_gets_one() {
    let mut project = Project::new();
    let path = project.app.join("framebind-app.properties");
    let manifest = project.text("framebind-app.properties");
    let cut = manifest
        .strip_suffix('\n')
        .expect("the template ends in a line feed");
    project.fake.file(&path, cut.as_bytes());
    project.add_plugin().expect("added");
    assert_eq!(
        project.text("framebind-app.properties"),
        format!(
            "{cut}\nplugin.star-rating.module = :plugin-star-rating\n\
             plugin.star-rating.class = {CLASS}\n"
        )
    );
}

/// Each refusal before any tool runs: exit 2, no tool run and every file as it was.
fn assert_refused_before_tools(project: &Project, message: &str) {
    let before = project.files();
    assert_refused(project.add_plugin(), Outcome::Setup, message);
    assert_eq!(project.files(), before, "{message}");
    assert!(project.fake.invocations().is_empty(), "{message}");
}

#[test]
fn a_missing_marker_writes_nothing() {
    let mut project = Project::new();
    let module = project.app.join("android/app/build.gradle.kts");
    let text = project.text("android/app/build.gradle.kts");
    let broken = text.replace("    // framebind add: plugins end\n", "");
    project.fake.file(&module, broken.as_bytes());
    assert_refused_before_tools(
        &project,
        "the build.gradle.kts of the module app.android.module names does not hold the \
         lines // framebind add: plugins begin and // framebind add: plugins end once each, in \
         that order; put back the pair framebind create writes",
    );
}

#[test]
fn a_kotlin_file_not_the_tools_is_refused() {
    let mut project = Project::new();
    let path = project.kotlin_path();
    project.fake.file(
        &path,
        b"package com.example.hello\n\nfun framebindPlugins() = listOf()\n",
    );
    assert_refused_before_tools(
        &project,
        "FramebindPlugins.kt does not start with the line // Written by framebind add; edit \
         with framebind add.; framebind add rewrites only its own file",
    );
    project.fake.remove(&path);
    assert_refused_before_tools(
        &project,
        "the app module has no FramebindPlugins.kt in the folder of the package \
         app.android.id names; framebind create writes it",
    );
}

#[test]
fn a_bad_entry_in_the_manifest_is_refused() {
    let mut project = Project::new();
    project.with_plugins(&[("alpha", "org.example.Outer$Inner")]);
    assert_refused_before_tools(
        &project,
        "line 23 of framebind-app.properties is a plugin class entry framebind add cannot \
         write into FramebindPlugins.kt (a Cargo package name between plugin. and .class, and \
         a top-level class name)",
    );
}

#[test]
fn missing_plugin_halves_are_refused() {
    let mut project = Project::new();
    let rust = project.plugin.join("rust/Cargo.toml");
    project.fake.remove(&rust);
    assert_refused_before_tools(
        &project,
        "the folder plugin.rust names in framebind-plugin.properties has no Cargo.toml",
    );
    project.fake.file(&rust, b"");
    let android = project.plugin.join("android/build.gradle.kts");
    project.fake.remove(&android);
    assert_refused_before_tools(
        &project,
        "the folder plugin.android names in framebind-plugin.properties has no \
         build.gradle.kts",
    );
    let descriptor = project.plugin.join("framebind-plugin.properties");
    project.fake.remove(&descriptor);
    assert_refused_before_tools(
        &project,
        "the plugin's folder has no framebind-plugin.properties; a plugin package holds one",
    );
}

#[test]
fn a_missing_views_crate_is_refused() {
    let mut project = Project::new();
    let views = project.app.join("crates/hello/Cargo.toml");
    project.fake.remove(&views);
    assert_refused_before_tools(
        &project,
        "the app's views crate has no Cargo.toml: framebind add looks for it in crates/<name> \
         of the workspace, where app.rust.crate is <name>-android",
    );
}

#[test]
fn a_crate_without_the_android_suffix_is_refused() {
    let mut project = Project::new();
    let manifest = project.text("framebind-app.properties").replace(
        "app.rust.crate = hello-android",
        "app.rust.crate = hello-library",
    );
    let path = project.app.join("framebind-app.properties");
    project.fake.file(&path, manifest.as_bytes());
    assert_refused_before_tools(
        &project,
        "app.rust.crate in framebind-app.properties does not end in -android, so framebind \
         add cannot tell the app's views crate; it adds to crates/<name> when app.rust.crate \
         is <name>-android",
    );
    let without = manifest.replace("app.rust.crate = hello-library\n", "");
    project.fake.file(&path, without.as_bytes());
    assert_refused_before_tools(
        &project,
        "framebind-app.properties has no app.rust.crate; add it",
    );
}

#[test]
fn outside_an_app_add_is_setup() {
    let mut project = Project::new();
    project.fake.current_folder("/work");
    assert_refused(
        project.add_plugin(),
        Outcome::Setup,
        "no framebind-app.properties in this folder or above; run framebind create <folder> \
         to start an app",
    );
}

const LINK_MESSAGE: &str = "plugin.rust in framebind-plugin.properties names a link to a folder \
    outside the plugin's folder; framebind add takes only folders inside it";

#[test]
fn a_link_out_of_the_plugin_is_refused() {
    let mut project = Project::new();
    let rust = project.plugin.join("rust");
    project
        .fake
        .folder(Path::new("/elsewhere/rust"))
        .link(&rust, Path::new("/elsewhere/rust"));
    assert_refused_before_tools(&project, LINK_MESSAGE);
    project.fake.unlink(&rust);
    let android = project.plugin.join("android");
    project
        .fake
        .folder(Path::new("/work/plugins/other"))
        .link(&android, Path::new("/work/plugins/other"));
    assert_refused_before_tools(
        &project,
        &LINK_MESSAGE.replace("plugin.rust", "plugin.android"),
    );
}

#[test]
fn a_link_that_stays_inside_passes() {
    let mut project = Project::new();
    let rust = project.plugin.join("rust");
    let inside = project.plugin.join("halves/rust");
    project.fake.folder(&inside).link(&rust, &inside);
    project
        .add_plugin()
        .expect("a link inside the plugin's folder is taken");
}

#[test]
fn a_link_into_nowhere_is_refused() {
    let mut project = Project::new();
    let rust = project.plugin.join("rust");
    project.fake.link(&rust, Path::new("/nowhere/rust"));
    assert_refused_before_tools(
        &project,
        "the real path of the plugin's folder or of a folder framebind-plugin.properties names \
         cannot be read",
    );
}

#[test]
fn a_gradle_file_not_utf8_is_refused() {
    let mut project = Project::new();
    let settings = project.app.join("android/settings.gradle.kts");
    project.fake.file(&settings, b"include(\":app\")\n\xff\n");
    assert_refused_before_tools(
        &project,
        "settings.gradle.kts in the folder app.android.project names is not UTF-8 text; save it \
         as UTF-8",
    );
}

#[test]
fn a_missing_module_build_file_is_refused() {
    let mut project = Project::new();
    let module = project.app.join("android/app/build.gradle.kts");
    project.fake.remove(&module);
    assert_refused_before_tools(
        &project,
        "the build.gradle.kts of the module app.android.module names cannot be read",
    );
}

#[test]
fn an_unreadable_current_folder_is_refused() {
    let mut project = Project::new();
    project.fake.current_folder_unreadable();
    assert_refused_before_tools(&project, "the current folder cannot be read");
}

#[test]
fn a_crlf_manifest_gets_crlf_entries() {
    let mut project = Project::new();
    let path = project.app.join("framebind-app.properties");
    let manifest = project
        .text("framebind-app.properties")
        .replace('\n', "\r\n");
    let cut = manifest.strip_suffix("\r\n").expect("a line ending");
    project.fake.file(&path, cut.as_bytes());
    project.add_plugin().expect("added");
    assert_eq!(
        project.text("framebind-app.properties"),
        format!(
            "{cut}\r\nplugin.star-rating.module = :plugin-star-rating\r\n\
             plugin.star-rating.class = {CLASS}\r\n"
        )
    );
}

#[test]
fn an_underscore_only_manifest_class_is_refused() {
    let mut project = Project::new();
    project.with_plugins(&[("alpha", "org._.AlphaPlugin")]);
    assert_refused_before_tools(
        &project,
        "line 23 of framebind-app.properties is a plugin class entry framebind add cannot \
         write into FramebindPlugins.kt (a Cargo package name between plugin. and .class, and \
         a top-level class name)",
    );
}

/// Two drives have no shared start, so the path stays as it is given.
#[cfg(windows)]
#[test]
fn a_path_to_another_drive_stays_whole() {
    let to = Path::new("D:\\plugins\\demo");
    assert_eq!(relative(Path::new("C:\\app\\android"), to), to);
    let shared = relative(
        Path::new("C:\\app\\android"),
        Path::new("C:\\plugins\\demo"),
    );
    assert_eq!(shared.as_os_str(), "../../plugins/demo");
}

#[test]
fn relative_paths_climb_then_descend() {
    let cases = [
        ("/a/b", "/a/c/d", "../c/d"),
        ("/a", "/a/b", "b"),
        ("/a", "/a", "."),
        ("/a/b/c", "/a", "../.."),
    ];
    for (from, to, expected) in cases {
        assert_eq!(
            relative(Path::new(from), Path::new(to)).as_os_str(),
            expected,
            "{from} to {to}"
        );
    }
}
