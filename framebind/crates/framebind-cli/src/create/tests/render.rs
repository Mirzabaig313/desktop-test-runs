//! The template's rendering: the file list, the placeholders, the pins and the defaults.

use std::path::{Path, PathBuf};

use crate::create::render::{Rendered, Values, fill, render};
use crate::exit::Outcome;
use crate::pins::{ANDROID_TARGETS, FRAMEWORK_VERSION, RUST_VERSION};
use crate::project::properties::parse;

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

#[test]
fn the_file_list_is_complete() {
    let paths: Vec<PathBuf> = hello().into_iter().map(|file| file.path).collect();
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
    ]
    .iter()
    .map(|path| path.split('/').collect())
    .collect();
    assert_eq!(paths, expected);
}

#[test]
fn no_placeholder_is_left() {
    for file in hello() {
        let path = file.path.to_string_lossy().into_owned();
        let text = String::from_utf8(file.bytes).expect("a text file");
        assert!(!path.contains("{{"), "{path}");
        assert!(!text.contains("{{"), "{path} holds a placeholder");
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
    for file in &files {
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
            "framebind-core",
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
    assert_eq!(keys, 6, "no plugin, permission or security.off key");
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
    for file in hello() {
        let text = String::from_utf8(file.bytes).expect("a text file");
        assert!(!text.contains('\r'), "{}: LF lines", file.path.display());
    }
}
