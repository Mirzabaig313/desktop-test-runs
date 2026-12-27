//! The template's rendering: the file list, the placeholders, the pins and the defaults.

use std::path::{Path, PathBuf};

use crate::create::render::{Rendered, Values, fill, render};
use crate::exit::Outcome;
use crate::pins::{
    ANDROID_TARGETS, FRAMEWORK_VERSION, JDK_MAJOR, MIN_SDK, PLATFORM_LEVEL, RUST_VERSION,
};
use crate::project::platforms::Platforms;
use crate::project::properties::parse;
use crate::system::fake::in_unix_form;

/// The app `framebind create hello-app --name "Hello App"` writes.
fn hello() -> Vec<Rendered> {
    render(&Values::new(
        "hello-app",
        "com.example.hello_app",
        "Hello App",
    ))
    .expect("rendered")
}

/// The text of the rendered file at `path`.
fn text_of<'a>(files: &'a [Rendered], path: &str) -> &'a str {
    let file = files
        .iter()
        .find(|file| file.path == Path::new(path))
        .unwrap_or_else(|| panic!("{path} is not written"));
    std::str::from_utf8(&file.bytes).expect("a text file")
}

/// Whether `file` is copied byte for byte: one of the four Gradle wrapper files (the JAR is not
/// text, and `gradlew.bat` has CRLF lines), a file of the Apple shell (Swift code may hold `{{`)
/// or a placeholder icon (PNG or ICO).
fn is_wrapper(file: &Rendered) -> bool {
    let path = in_unix_form(&file.path.to_string_lossy());
    path == "android/gradlew"
        || path == "android/gradlew.bat"
        || path.starts_with("android/gradle/wrapper/")
        || path.starts_with("apple/FramebindHost/")
        || path.ends_with(".png")
        || path.ends_with(".ico")
}

/// The rendered files that hold text with placeholders, as `(path, text)`.
fn text_files(files: Vec<Rendered>) -> Vec<(String, String)> {
    files
        .into_iter()
        .filter(|file| !is_wrapper(file))
        .map(|file| {
            let path = in_unix_form(&file.path.to_string_lossy());
            let text = String::from_utf8(file.bytes).unwrap_or_else(|_| panic!("{path}: text"));
            (path, text)
        })
        .collect()
}

#[test]
fn the_android_file_list_is_complete() {
    let android = Platforms::parse("android").expect("a platforms list");
    let values = Values::new("hello-app", "com.example.hello_app", "Hello App");
    let paths: Vec<PathBuf> = render(&values.with_platforms(android))
        .expect("rendered")
        .into_iter()
        .map(|file| file.path)
        .collect();
    let expected: Vec<PathBuf> = [
        "Cargo.toml",
        "rust-toolchain.toml",
        "framebind-app.properties",
        "README.md",
        ".gitignore",
        ".gitattributes",
        "crates/hello-app/Cargo.toml",
        "crates/hello-app/src/lib.rs",
        "crates/hello-app/src/tests.rs",
        "crates/hello-app-android/Cargo.toml",
        "crates/hello-app-android/src/lib.rs",
        "crates/hello-app-android/build.rs",
        "android/settings.gradle.kts",
        "android/build.gradle.kts",
        "android/gradle.properties",
        "android/gradlew",
        "android/gradlew.bat",
        "android/gradle/wrapper/gradle-wrapper.jar",
        "android/gradle/wrapper/gradle-wrapper.properties",
        "android/app/build.gradle.kts",
        "android/app/proguard-rules.pro",
        "android/app/src/main/AndroidManifest.xml",
        "android/app/src/main/res/values/strings.xml",
        "android/app/src/main/res/values/themes.xml",
        "android/app/src/main/res/xml/data_extraction_rules.xml",
        "android/app/src/main/java/com/example/hello_app/MainActivity.kt",
        "android/app/src/main/java/com/example/hello_app/FramebindPlugins.kt",
    ]
    .iter()
    .map(|path| path.split('/').collect())
    .collect();
    assert_eq!(paths, expected);
}

#[test]
fn no_placeholder_is_left() {
    for (path, text) in text_files(hello()) {
        assert!(!path.contains("{{"), "{path}");
        assert!(!text.contains("{{"), "{path} holds a placeholder");
    }
    for file in hello() {
        assert!(!file.path.to_string_lossy().contains("{{"));
    }
}

#[test]
fn an_unknown_placeholder_fails_the_render() {
    let values = Values::new("hello", "com.example.hello", "Hello");
    for text in ["name {{crates}}", "name {{crate", "{{}}", "{{ crate }}"] {
        let failure = fill("README.md", text, &values).expect_err(text);
        assert_eq!(failure.outcome(), Outcome::StepFailed, "{text}");
        assert_eq!(
            failure.message(),
            Some(
                "the template file README.md holds an unknown placeholder; this build of framebind is broken"
            ),
            "{text}"
        );
    }
    assert_eq!(
        fill("README.md", "{{crate}} {{crate_snake}} {{library}} {{id}} {{id_path}} {{label}} {{version}}", &values)
            .as_deref(),
        Ok(format!("hello hello hello_android com.example.hello com/example/hello Hello {FRAMEWORK_VERSION}").as_str())
    );
    assert_eq!(fill("x", "} { }{", &values).as_deref(), Ok("} { }{"));
}

#[test]
fn a_value_is_never_read_as_a_placeholder() {
    let values = Values::new("hello", "com.example.hello", "Say {{crate}}");
    let files = render(&values).expect("a label may hold braces");
    assert!(text_of(&files, "crates/hello/src/lib.rs").contains("\"Say {{crate}}\""));
}

#[test]
fn every_framework_part_is_pinned_exactly() {
    let files = hello();
    let workspace = text_of(&files, "Cargo.toml");
    let pinned = format!("\"={FRAMEWORK_VERSION}\"");
    let mut named = Vec::new();
    // Dependency lines are in the manifests; a comment of another file may start with
    // `framebind-`.
    for file in files
        .iter()
        .filter(|file| file.path.file_name() == Some("Cargo.toml".as_ref()))
    {
        let text = std::str::from_utf8(&file.bytes).expect("a text file");
        for line in text.lines().map(str::trim) {
            let Some(name) = line
                .strip_prefix("framebind-")
                .and_then(|rest| rest.split([' ', '.', '=']).next())
            else {
                continue;
            };
            let name = format!("framebind-{name}");
            if line.ends_with(".workspace = true") {
                let pin = format!("{name} = {pinned}");
                assert!(
                    workspace.lines().any(|root| root.trim() == pin),
                    "{}: {name} is not pinned at ={FRAMEWORK_VERSION} in Cargo.toml",
                    file.path.display()
                );
            } else {
                assert_eq!(
                    line,
                    format!("{name} = {pinned}"),
                    "{}: a framework part not at exactly the tool's version",
                    file.path.display()
                );
            }
            named.push(name);
        }
    }
    named.sort();
    named.dedup();
    assert_eq!(
        named,
        [
            "framebind-android",
            "framebind-apple",
            "framebind-core",
            "framebind-desktop",
            "framebind-test",
            "framebind-widgets"
        ]
    );
}

#[test]
fn screenshots_are_off_by_default() {
    let files = hello();
    let manifest = parse(text_of(&files, "framebind-app.properties")).expect("the manifest reads");
    assert_eq!(manifest.get("app.allow-screenshots"), Some("false"));
    assert_eq!(
        manifest.get("app.android.id"),
        Some("com.example.hello_app")
    );
    assert_eq!(manifest.get("app.rust.crate"), Some("hello-app-android"));
    assert_eq!(manifest.get("app.rust.workspace"), Some("."));
    assert_eq!(manifest.get("app.android.project"), Some("android"));
    assert_eq!(manifest.get("app.android.module"), Some(":app"));
    let keys = text_of(&files, "framebind-app.properties")
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .count();
    assert_eq!(keys, 6, "no plugin, permission, security.off or Apple key");
}

#[test]
fn the_names_reach_their_files() {
    let files = hello();
    let workspace = text_of(&files, "Cargo.toml");
    assert!(workspace.contains("\"crates/hello-app\""));
    assert!(workspace.contains("\"crates/hello-app-android\""));
    assert!(!workspace.contains("[patch"), "an app needs no patch");
    let android = text_of(&files, "crates/hello-app-android/Cargo.toml");
    assert!(android.contains("name = \"hello-app-android\""));
    assert!(android.contains("name = \"hello_app_android\""));
    assert!(android.contains("crate-type = [\"cdylib\"]"));
    assert!(android.contains("hello-app = { path = \"../hello-app\" }"));
    let library = text_of(&files, "crates/hello-app-android/src/lib.rs");
    assert!(library.contains("framebind_android::app!("));
    assert!(library.contains("hello_app::app"));
    let build = text_of(&files, "crates/hello-app-android/build.rs");
    assert!(build.contains("-Wl,--no-undefined"));
    let views = text_of(&files, "crates/hello-app/src/lib.rs");
    assert!(views.starts_with("#![forbid(unsafe_code)]"));
    assert!(views.contains("\"Hello App\""));
    assert!(views.contains("\"Add one\""));
    assert!(views.contains("mod tests;"));
    let tests = text_of(&files, "crates/hello-app/src/tests.rs");
    for call in ["TestApp::new", "Finder::label(\"Add one\")", ".shows("] {
        assert!(tests.contains(call), "the test lacks {call}");
    }
    let toolchain = text_of(&files, "rust-toolchain.toml");
    assert!(toolchain.contains(&format!("channel = \"{RUST_VERSION}\"")));
    for target in ANDROID_TARGETS {
        assert!(toolchain.contains(&format!("\"{target}\"")), "{target}");
    }
}

#[test]
fn the_git_files_keep_the_build_out() {
    let files = hello();
    let ignored = text_of(&files, ".gitignore");
    for line in [
        "target/",
        "android/.gradle/",
        "android/build/",
        "local.properties",
    ] {
        assert!(ignored.lines().any(|kept| kept == line), "{line}");
    }
    assert!(
        !ignored.contains("Cargo.lock"),
        "the app's lock is committed"
    );
    let attributes = text_of(&files, ".gitattributes");
    for line in ["*.bat text eol=crlf", "*.jar binary"] {
        assert!(attributes.lines().any(|kept| kept == line), "{line}");
    }
}

#[test]
fn every_text_file_has_lf_lines() {
    for (path, text) in text_files(hello()) {
        assert!(!text.contains('\r'), "{path}: LF lines");
    }
}

const MARKER_BEGIN: &str = "// framebind add: plugins begin";
const MARKER_END: &str = "// framebind add: plugins end";

/// `xml` with its comments removed, so a rule that only a comment names never passes a check.
fn without_comments(xml: &str) -> String {
    let mut live = String::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<!--") {
        live.push_str(&rest[..start]);
        let end = rest[start..].find("-->").expect("a comment ends");
        rest = &rest[start + end + 3..];
    }
    live.push_str(rest);
    live
}

/// The value of attribute `android:<name>` in `xml`, at its first place.
fn android_attribute<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("android:{name}=\"");
    let start = xml.find(&key)? + key.len();
    let end = xml[start..].find('"')?;
    Some(&xml[start..start + end])
}

const MANIFEST: &str = "android/app/src/main/AndroidManifest.xml";

#[test]
fn the_manifest_keeps_every_security_default() {
    let files = hello();
    let manifest = without_comments(text_of(&files, MANIFEST));
    for (name, value) in [
        ("allowBackup", "false"),
        ("dataExtractionRules", "@xml/data_extraction_rules"),
        ("memtagMode", "${framebindMemtag}"),
        ("usesCleartextTraffic", "false"),
        ("hardwareAccelerated", "false"),
        ("exported", "true"),
        ("label", "@string/app_name"),
        ("name", "android.hardware.vulkan.version"),
        ("version", "0x401000"),
        ("required", "true"),
    ] {
        assert_eq!(android_attribute(&manifest, name), Some(value), "{name}");
    }
    // The host fails a debuggable build's start without the first four of these, and every
    // other one keeps a rotation, a theme switch or a keyboard from recreating the activity.
    assert_eq!(
        android_attribute(&manifest, "configChanges"),
        Some(
            "orientation|screenSize|screenLayout|smallestScreenSize|uiMode|fontScale|density|\
             fontWeightAdjustment|keyboard|keyboardHidden|navigation"
        )
    );
    assert!(manifest.contains("<uses-feature"));
    // The launcher activity is the only exported component, and the template has no other.
    assert_eq!(manifest.matches("android:exported=").count(), 1);
    for component in ["<service", "<receiver", "<provider"] {
        assert!(!manifest.contains(component), "{component}");
    }
    for absent in ["uses-permission", "debuggable", "networkSecurityConfig"] {
        assert!(!manifest.contains(absent), "{absent}");
    }
}

#[test]
fn the_rules_exclude_every_backup_domain() {
    let files = hello();
    let rules = without_comments(text_of(
        &files,
        "android/app/src/main/res/xml/data_extraction_rules.xml",
    ));
    for section in ["cloud-backup", "device-transfer"] {
        let start = rules
            .find(&format!("<{section}>"))
            .unwrap_or_else(|| panic!("no {section}"));
        let end = rules.find(&format!("</{section}>")).expect("closed");
        let body = &rules[start..end];
        for domain in [
            "root",
            "file",
            "database",
            "sharedpref",
            "external",
            "device_root",
            "device_file",
            "device_database",
            "device_sharedpref",
        ] {
            let line = format!("<exclude domain=\"{domain}\" path=\".\" />");
            assert!(body.contains(&line), "{section} leaves {domain}");
        }
        assert!(!body.contains("<include"), "{section} includes a path");
    }
}

#[test]
fn both_marker_pairs_are_present() {
    let files = hello();
    for path in [
        "android/settings.gradle.kts",
        "android/app/build.gradle.kts",
    ] {
        let lines: Vec<&str> = text_of(&files, path).lines().map(str::trim).collect();
        let at = |wanted: &str| -> usize {
            let found: Vec<usize> = (0..lines.len()).filter(|n| lines[*n] == wanted).collect();
            assert_eq!(found.len(), 1, "{path}: exactly one `{wanted}` line");
            found[0]
        };
        let (begin, end) = (at(MARKER_BEGIN), at(MARKER_END));
        assert!(begin < end, "{path}: begin comes first");
        assert!(
            lines[begin + 1..end].iter().all(|line| line.is_empty()),
            "{path}: nothing between the markers in a new app"
        );
    }
    let app = text_of(&files, "android/app/build.gradle.kts");
    let (before, after) = app.split_once(MARKER_BEGIN).expect("a begin marker");
    assert!(
        before
            .trim_end()
            .lines()
            .rev()
            .any(|line| line == "dependencies {"),
        "the app's markers sit in its dependencies block"
    );
    let after_end = after.split_once(MARKER_END).expect("an end marker").1;
    assert_eq!(
        after_end.lines().find(|line| !line.trim().is_empty()),
        Some("}")
    );
    let settings = text_of(&files, "android/settings.gradle.kts");
    assert!(settings.find("include(\":app\")") < settings.find(MARKER_BEGIN));
}

#[test]
fn the_plugin_list_is_the_tools_file() {
    let files = hello();
    let path = "android/app/src/main/java/com/example/hello_app/FramebindPlugins.kt";
    let list = text_of(&files, path);
    assert_eq!(
        list.lines().next(),
        Some("// Written by framebind add; edit with framebind add.")
    );
    assert!(list.contains("package com.example.hello_app\n"));
    assert!(list.contains("import dev.framebind.host.plugin.Plugin\n"));
    assert!(list.contains("fun framebindPlugins(): List<Plugin> = listOf()"));
    let activity = text_of(
        &files,
        path.replace("FramebindPlugins", "MainActivity").as_str(),
    );
    for line in [
        "package com.example.hello_app\n",
        "class MainActivity : HostActivity() {",
        "override val nativeLibrary = \"hello_app_android\"",
        "override val allowScreenshots = BuildConfig.ALLOW_SCREENSHOTS",
        "override val plugins = framebindPlugins()",
    ] {
        assert!(activity.contains(line), "MainActivity lacks {line}");
    }
}

#[test]
fn the_activity_sits_in_the_id_path() {
    let values = Values::new("notes-app", "org.acme.notes", "Notes");
    let files = render(&values).expect("rendered");
    let mut kotlin = Vec::new();
    for file in &files {
        let path = in_unix_form(&file.path.to_string_lossy());
        if path.ends_with(".kt") {
            kotlin.push(path);
        }
    }
    kotlin.sort();
    assert_eq!(
        kotlin,
        [
            "android/app/src/main/java/org/acme/notes/FramebindPlugins.kt",
            "android/app/src/main/java/org/acme/notes/MainActivity.kt",
        ]
    );
    for path in &kotlin {
        assert!(
            text_of(&files, path).contains("package org.acme.notes\n"),
            "{path}"
        );
    }
    let build = text_of(&files, "android/app/build.gradle.kts");
    assert!(build.contains("namespace = \"org.acme.notes\""));
}

#[test]
fn the_versions_follow_the_tool() {
    let files = hello();
    let root = text_of(&files, "android/build.gradle.kts");
    let plugin = format!("id(\"dev.framebind.app\") version \"{FRAMEWORK_VERSION}\" apply false");
    assert!(root.lines().any(|line| line.trim() == plugin), "{root}");
    let app = text_of(&files, "android/app/build.gradle.kts");
    assert!(
        app.lines()
            .any(|line| line.trim() == "id(\"dev.framebind.app\")")
    );
    for line in [
        format!("implementation(\"dev.framebind:host:{FRAMEWORK_VERSION}\")"),
        "testImplementation(\"junit:junit:4.13.2\")".to_owned(),
        format!("compileSdk = {PLATFORM_LEVEL}"),
        format!("minSdk = {MIN_SDK}"),
        format!("targetSdk = {PLATFORM_LEVEL}"),
        format!("sourceCompatibility = JavaVersion.VERSION_{JDK_MAJOR}"),
        format!("jvmTarget.set(JvmTarget.JVM_{JDK_MAJOR})"),
        "manifest.set(file(\"../../framebind-app.properties\"))".to_owned(),
    ] {
        assert!(
            app.lines().any(|found| found.trim() == line),
            "app/build.gradle.kts lacks {line}"
        );
    }
}

#[test]
fn the_plugin_alone_sets_the_application_id() {
    let files = hello();
    for (path, text) in text_files(hello()) {
        if path.starts_with("android/") && path.contains("gradle") {
            assert!(
                !text.contains("applicationId"),
                "{path}: the manifest holds the id"
            );
        }
    }
    assert!(!text_of(&files, "README.md").contains("applicationId"));
    assert!(text_of(&files, "README.md").contains("`namespace`"));
}

#[test]
fn the_release_build_is_minified_and_debug_signed() {
    let files = hello();
    let app = text_of(&files, "android/app/build.gradle.kts");
    for line in [
        "manifestPlaceholders[\"framebindMemtag\"] = \"sync\"",
        "manifestPlaceholders[\"framebindMemtag\"] = \"async\"",
        "signingConfig = signingConfigs.getByName(\"debug\")",
        "isMinifyEnabled = true",
    ] {
        assert_eq!(
            app.lines().filter(|found| found.trim() == line).count(),
            1,
            "{line}"
        );
    }
    let debug = app.find("debug {").expect("a debug block");
    let release = app.find("release {").expect("a release block");
    assert!(app.find("= \"sync\"") > Some(debug) && app.find("= \"sync\"") < Some(release));
    assert!(app.find("= \"async\"") > Some(release));
}

#[test]
fn the_gradle_root_names_no_framework_folder() {
    let files = hello();
    let settings = text_of(&files, "android/settings.gradle.kts");
    assert!(settings.contains("rootProject.name = \"hello-app\""));
    assert!(settings.contains("RepositoriesMode.FAIL_ON_PROJECT_REPOS"));
    assert!(settings.contains("include(\":app\")"));
    for (path, text) in text_files(hello()) {
        if path.starts_with("android/") {
            for foreign in ["includeBuild", "project(\":host\")", "../../../", "mobile/"] {
                assert!(!text.contains(foreign), "{path} holds {foreign}");
            }
        }
    }
}

/// Maven Central comes before the Plugin Portal: Gradle stops at a repository that does not
/// answer, and the framework's plugin is on both. Google's repository is asked for its own groups.
#[test]
fn plugins_come_from_google_and_central_before_the_portal() {
    let files = hello();
    let settings = text_of(&files, "android/settings.gradle.kts");
    let plugins = settings
        .split_once("dependencyResolutionManagement {")
        .expect("both blocks")
        .0;
    let lines: Vec<&str> = plugins
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("//") && (line.contains('(') || *line == "google {"))
        .collect();
    assert_eq!(
        lines,
        [
            "google {",
            r#"includeGroupByRegex("com\\.android(\\..*)?")"#,
            r#"includeGroupByRegex("com\\.google(\\..*)?")"#,
            r#"includeGroupByRegex("androidx(\\..*)?")"#,
            "mavenCentral()",
            "gradlePluginPortal()",
        ]
    );
}

#[test]
fn a_label_with_percent_signs_is_written_unformatted() {
    let label = "Save 5% */ $x -- 10%";
    let files = render(&Values::new("hello-app", "com.example.hello_app", label)).expect("ok");
    let strings = text_of(&files, "android/app/src/main/res/values/strings.xml");
    let line = format!("<string name=\"app_name\" formatted=\"false\">{label}</string>");
    assert_eq!(strings.matches(label).count(), 1);
    assert!(
        strings.lines().any(|found| found.trim() == line),
        "{strings}"
    );
    // Elsewhere the label could end a Kotlin comment or break a string or an XML comment.
    let mut holding: Vec<String> = text_files(files)
        .into_iter()
        .filter(|(_, text)| text.contains(label))
        .map(|(path, _)| path)
        .collect();
    holding.sort();
    assert_eq!(
        holding,
        [
            "README.md",
            "android/app/src/main/res/values/strings.xml",
            "apple/App/iOS/Info.plist",
            "apple/App/macOS/Info.plist",
            "crates/hello-app/src/lib.rs",
            "framebind-apple.properties",
            "framebind-desktop.properties",
        ]
    );
}

#[test]
fn only_gradlew_is_executable() {
    let executable: Vec<String> = hello()
        .into_iter()
        .filter(|file| file.executable)
        .map(|file| in_unix_form(&file.path.to_string_lossy()))
        .collect();
    assert_eq!(executable, ["android/gradlew"]);
}
