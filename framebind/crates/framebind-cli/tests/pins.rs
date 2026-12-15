//! The drift test: each pin `framebind --version` prints against the file of the framework that
//! holds the same value. A failure names the file. The sources are not part of the published
//! crate, so this test runs in the repository only.

use std::path::PathBuf;
use std::process::Command;

/// The framework's root folder (`framebind/`), two folders above this crate.
fn framework_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A text source of the framework, with `\r` removed so a Windows checkout reads the same, and
/// with its comment lines removed (see [`live_lines`]).
fn source(relative: &str) -> String {
    let path = framework_root().join(relative);
    match std::fs::read_to_string(&path) {
        Ok(text) => live_lines(&text.replace('\r', "")),
        Err(error) => panic!("{relative}: cannot be read: {error}"),
    }
}

/// The lines of `text` that are not comments, so a pin left behind in a comment (a commented-out
/// dependency line, a `#` entry of the toolchain's targets) never passes a check. A line is a
/// comment when it starts, after its indent, with `//`, `/*`, `*` (Java, Kotlin) or `#`
/// (TOML, shell, properties).
fn live_lines(text: &str) -> String {
    let mut live = String::with_capacity(text.len());
    for line in text.lines() {
        let start = line.trim_start();
        if ["//", "/*", "*", "#"]
            .iter()
            .any(|comment| start.starts_with(comment))
        {
            continue;
        }
        live.push_str(line);
        live.push('\n');
    }
    live
}

/// The value of the `--version` line whose first word is `label`.
fn pin(label: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
        .arg("--version")
        .output()
        .expect("the framebind binary runs");
    assert!(output.status.success(), "framebind --version exits 0");
    let text = String::from_utf8(output.stdout).expect("--version prints UTF-8");
    pin_in(&text, label)
}

fn pin_in(version_text: &str, label: &str) -> String {
    version_text
        .lines()
        .find_map(|line| line.strip_prefix(label)?.strip_prefix(' '))
        .unwrap_or_else(|| panic!("framebind --version prints no `{label}` line"))
        .to_owned()
}

/// The text between `before` and `after` on the one line of `text` that holds `before`.
fn between(file: &str, text: &str, before: &str, after: &str) -> Result<String, String> {
    let mut lines = text.lines().filter(|line| line.contains(before));
    let (Some(line), None) = (lines.next(), lines.next()) else {
        return Err(format!("{file}: not exactly one line holds `{before}`"));
    };
    let start = line.find(before).expect("the line holds it, checked above") + before.len();
    let rest = &line[start..];
    let end = rest
        .find(after)
        .ok_or_else(|| format!("{file}: no `{after}` after `{before}`"))?;
    Ok(rest[..end].to_owned())
}

/// Fails naming `file` when the value found there differs from the pin.
fn expect_equal(file: &str, what: &str, found: Result<String, String>, pinned: &str) {
    match found {
        Ok(found) => assert_eq!(found, pinned, "{file}: {what} differs from the tool's pin"),
        Err(message) => panic!("{message}"),
    }
}

/// The quoted strings of the `targets = [ ... ]` list of a toolchain file.
fn toolchain_targets(file: &str, text: &str) -> Result<Vec<String>, String> {
    let start = text
        .find("targets = [")
        .ok_or_else(|| format!("{file}: no `targets = [` list"))?;
    let list = &text[start..];
    let end = list
        .find(']')
        .ok_or_else(|| format!("{file}: the targets list does not end"))?;
    Ok(list[..end]
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect())
}

#[test]
fn rust_matches_the_toolchain_file() {
    let file = "rust-toolchain.toml";
    let text = source(file);
    expect_equal(
        file,
        "channel",
        between(file, &text, "channel = \"", "\""),
        &pin("rust"),
    );
    let targets = toolchain_targets(file, &text).unwrap_or_else(|message| panic!("{message}"));
    for target in pin("rust-targets").split(' ') {
        assert!(
            targets.iter().any(|listed| listed == target),
            "{file}: targets lacks {target}"
        );
    }
}

#[test]
fn ndk_matches_the_gradle_plugin() {
    let file = "android/build-logic/src/main/java/dev/framebind/gradle/FramebindAppPlugin.java";
    let text = source(file);
    expect_equal(
        file,
        "NDK_VERSION",
        between(file, &text, "String NDK_VERSION = \"", "\""),
        &pin("ndk"),
    );
}

#[test]
fn cargo_ndk_matches_the_install_hint() {
    let file = "android/build-logic/src/main/java/dev/framebind/gradle/Executables.java";
    let text = source(file);
    assert!(
        text.contains("cargo install cargo-ndk --locked"),
        "{file}: no `cargo install cargo-ndk --locked` hint"
    );
    expect_equal(
        file,
        "the cargo-ndk install hint",
        between(file, &text, " --version ", ")"),
        &pin("cargo-ndk"),
    );
}

#[test]
fn build_tools_match_the_build_script() {
    let file = "scripts/build-android.sh";
    let text = source(file);
    expect_equal(
        file,
        "the zipalign= line",
        between(
            file,
            &text,
            "zipalign=\"$sdk_dir/build-tools/",
            "/zipalign\"",
        ),
        &pin("build-tools"),
    );
}

#[test]
fn sdk_levels_match_the_host_module() {
    let file = "android/host/build.gradle.kts";
    let text = source(file);
    expect_equal(
        file,
        "compileSdk",
        line_value(file, &text, "compileSdk = "),
        &pin("platform"),
    );
    expect_equal(
        file,
        "minSdk",
        line_value(file, &text, "minSdk = "),
        &pin("min-sdk"),
    );
}

/// The rest of the one line of `text` that starts, after its indent, with `key`.
fn line_value(file: &str, text: &str, key: &str) -> Result<String, String> {
    let mut lines = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix(key));
    match (lines.next(), lines.next()) {
        (Some(value), None) => Ok(value.trim().to_owned()),
        _ => Err(format!("{file}: not exactly one line starts with `{key}`")),
    }
}

#[test]
fn gradle_matches_the_wrapper() {
    let file = "android/gradle/wrapper/gradle-wrapper.properties";
    let text = source(file);
    expect_equal(
        file,
        "distributionUrl",
        between(
            file,
            &text,
            "distributionUrl=https\\://services.gradle.org/distributions/gradle-",
            "-bin.zip",
        ),
        &pin("gradle"),
    );
    expect_equal(
        file,
        "distributionSha256Sum",
        line_value(file, &text, "distributionSha256Sum="),
        &pin("gradle-sha256"),
    );
}

#[test]
fn agp_matches_the_plugin_build() {
    let file = "android/build-logic/build.gradle.kts";
    let text = source(file);
    expect_equal(
        file,
        "the Android Gradle plugin dependency",
        between(file, &text, "\"com.android.tools.build:gradle:", "\""),
        &pin("android-gradle-plugin"),
    );
}

/// `[workspace.package] version` of a workspace manifest.
fn workspace_version(file: &str, text: &str) -> Result<String, String> {
    let mut in_section = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_section = line == "[workspace.package]";
        } else if in_section && let Some(value) = line.strip_prefix("version = \"") {
            return value
                .strip_suffix('"')
                .map(str::to_owned)
                .ok_or_else(|| format!("{file}: the workspace version is not one string"));
        }
    }
    Err(format!("{file}: no [workspace.package] version"))
}

#[test]
fn version_matches_the_workspace() {
    let file = "Cargo.toml";
    let text = source(file);
    expect_equal(
        file,
        "[workspace.package] version",
        workspace_version(file, &text),
        &pin("framebind"),
    );
}

#[test]
fn publishing_reads_the_workspace_version() {
    let file = "android/gradle/publishing.gradle.kts";
    let text = source(file);
    for needed in [
        "fun findWorkspaceManifest(): RegularFile",
        "folder.resolve(\"Cargo.toml\")",
        "inSection = line == \"[workspace.package]\"",
        "Regex(\"\"\"^version\\s*=\\s*\"([^\"]+)\"$\"\"\")",
    ] {
        assert!(text.contains(needed), "{file}: lacks `{needed}`");
    }
    assert!(
        has_line(&text, "version = workspaceVersion()"),
        "{file}: no line `version = workspaceVersion()`"
    );
    // The script reads the nearest `Cargo.toml` above the project that applies it, which is
    // the workspace manifest from each of the three projects that publish: the host and the
    // Gradle plugin in `android/<name>/`, and the HTTPS plugin's Kotlin half in
    // `plugins/https/android/`.
    for (project, apply) in [
        ("android/host", "../gradle/publishing.gradle.kts"),
        ("android/build-logic", "../gradle/publishing.gradle.kts"),
        (
            "plugins/https/android",
            "../../../android/gradle/publishing.gradle.kts",
        ),
    ] {
        let build = format!("{project}/build.gradle.kts");
        assert!(
            has_line(&source(&build), &format!("apply(from = \"{apply}\")")),
            "{build}: does not apply {apply}"
        );
    }
}

/// Whether one line of `text`, without its indent, is exactly `wanted`.
fn has_line(text: &str, wanted: &str) -> bool {
    text.lines().any(|line| line.trim() == wanted)
}

/// The lines of section `[header]` of a manifest: from its header to the next header, trimmed,
/// blank lines left out (the caller's `source` has removed the comments).
fn section(file: &str, text: &str, header: &str) -> Result<Vec<String>, String> {
    let mut lines = text.lines().map(str::trim);
    if !lines.any(|line| line == header) {
        return Err(format!("{file}: no {header} section"));
    }
    Ok(lines
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

/// The template's profiles against the workspace's: the Gradle plugin builds debug variants
/// with `--profile android-dev`, and profiles apply from the app's own workspace only.
#[test]
fn template_profiles_match_the_workspace() {
    let template = "crates/framebind-cli/src/create/templates/Cargo.toml.in";
    let template_text = source(template);
    let workspace_text = source("Cargo.toml");
    for header in ["[profile.android-dev]", "[profile.release]"] {
        let found = section(template, &template_text, header);
        let wanted = section("Cargo.toml", &workspace_text, header);
        match (found, wanted) {
            (Ok(found), Ok(wanted)) => assert_eq!(
                found, wanted,
                "{template}: {header} differs from Cargo.toml's"
            ),
            (Err(message), _) | (_, Err(message)) => panic!("{message}"),
        }
    }
}
