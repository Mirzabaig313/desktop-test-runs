//! The drift test: each pin `framebind --version` prints against the file of the framework that
//! holds the same value. A failure names the file. The sources are not part of the published
//! crate, so this test runs in the repository only.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The tool's own list, which has no other way out of a program.
#[path = "../src/add/plugins.rs"]
mod plugins;
mod support;
mod version;

use plugins::{PLUGINS, Plugin};
use support::TempFolder;
use version::pin;

/// The framework's root folder, two folders above this crate.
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

/// The dependencies whose exact version was checked for something a newer one can change
/// (D-PROC-19): any other exact version would keep an app from building beside a crate that needs a
/// newer patch.
const EXACT: [&str; 6] = [
    "accesskit_windows",
    "harfrust",
    "image-webp",
    "naga",
    "read-fonts",
    "zune-jpeg",
];

#[test]
fn only_dependencies_with_a_reason_are_exact() {
    let text = source("Cargo.toml");
    let (_, dependencies) = text
        .split_once("[workspace.dependencies]")
        .expect("Cargo.toml has the table");
    let table = dependencies.split("\n[").next().unwrap_or(dependencies);
    let mut exact: Vec<&str> = table
        .lines()
        .filter(|line| line.contains("\"="))
        .filter_map(|line| line.split_once(" = ").map(|(name, _)| name))
        .collect();
    exact.sort_unstable();
    assert_eq!(exact, EXACT);
}

/// Our crates are released together, so each asks for the others' exact version: with a looser one
/// an update could mix two releases.
#[test]
fn our_crates_ask_for_each_others_exact_version() {
    let version = pin("framebind");
    let mut seen = 0;
    for folder in ["crates", "plugins", "vendor"] {
        for file in manifests(&framework_root().join(folder)) {
            let text = fs::read_to_string(&file).expect("a manifest is readable");
            for line in live_lines(&text).lines() {
                let is_ours = line.contains("path = \"") && line.contains("version = \"");
                if is_ours {
                    let want = format!("version = \"={version}\"");
                    assert!(line.contains(&want), "{}: {line}", file.display());
                    seen += 1;
                }
            }
        }
    }
    assert!(seen > 40, "{seen} dependencies between our crates");
}

/// The `Cargo.toml` files below `folder`, up to three folders deep, build output left out.
fn manifests(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![(folder.to_path_buf(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        for entry in fs::read_dir(&folder).expect("a folder of the framework is readable") {
            let path = entry.expect("its entries are readable").path();
            if path.is_dir() && depth < 3 && !path.ends_with("target") && !path.ends_with("build") {
                folders.push((path, depth + 1));
            } else if path.ends_with("Cargo.toml") {
                found.push(path);
            }
        }
    }
    found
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

/// The limits of a window title and an app id, which `framebind-desktop.properties` is read with,
/// against the ones the desktop hosts check at start and `app!` checks at compile time.
#[test]
fn identity_limits_match_the_desktop_hosts() {
    let host = "crates/framebind-host/src/app_config/identity/mod.rs";
    let tool = "crates/framebind-cli/src/pins/mod.rs";
    for name in ["MAX_WINDOW_TITLE_BYTES", "MAX_APP_ID_BYTES"] {
        let line = format!("const {name}: usize = ");
        let pinned = between(tool, &source(tool), &line, ";").unwrap_or_else(|why| panic!("{why}"));
        expect_equal(
            host,
            name,
            between(host, &source(host), &line, ";"),
            &pinned,
        );
    }
}

/// The libraries a Linux program may need: the tool's list and the one of the script that builds the
/// gallery.
#[test]
fn linux_libraries_match_the_desktop_script() {
    let script = "scripts/build-desktop.sh";
    let tool = "crates/framebind-cli/src/pins/mod.rs";
    let listed = between(script, &source(script), "allowed_libraries=(", ")")
        .unwrap_or_else(|why| panic!("{why}"));
    let text = source(tool);
    let (_, after) = text
        .split_once("const LINUX_LIBRARIES: [&str; 5] = [")
        .unwrap_or_else(|| panic!("{tool}: no LINUX_LIBRARIES"));
    let (pinned, _) = after.split_once(']').expect("the list ends");
    let sorted = |text: &str, ends: &[char]| {
        let mut names: Vec<String> = text
            .split(ends)
            .filter(|name| !name.trim().is_empty())
            .map(|name| name.trim().trim_matches('"').to_owned())
            .collect();
        names.sort_unstable();
        names
    };
    assert_eq!(sorted(&listed, &[' ']), sorted(pinned, &[',']));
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
        // The template's platform block markers are not part of a manifest.
        .filter(|line| !line.is_empty() && !line.starts_with("{{"))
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

/// The crates the workspace builds for size that no new app holds: the gallery and its example, the
/// Glass look, the motion helpers and the plugins. An app that takes one adds its line by hand.
const SIZED_CRATES_NOT_IN_A_NEW_APP: [&str; 10] = [
    "framebind-gallery",
    "framebind-gallery-android",
    "framebind-look-glass",
    "framebind-motion",
    "framebind-plugin-connectivity",
    "framebind-plugin-demo",
    "framebind-plugin-file-picker",
    "framebind-plugin-https",
    "framebind-plugin-live-update",
    "framebind-widget-pack-example",
];

/// The crates with a release profile of their own in manifest `text`, sorted.
fn sized_crates(text: &str) -> Vec<&str> {
    let mut names: Vec<&str> = text
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("[profile.release.package.")?
                .strip_suffix(']')
        })
        .collect();
    names.sort_unstable();
    names
}

/// The crates built for size: every one of the workspace is in the template with the same lines, or
/// is named above as one no new app holds. `tests/template.rs` proves that a new app holds each
/// crate the template names.
#[test]
fn template_sizes_the_crates_the_workspace_does() {
    let template = "crates/framebind-cli/src/create/templates/Cargo.toml.in";
    let template_text = source(template);
    let workspace_text = source("Cargo.toml");
    let sized = sized_crates(&template_text);
    assert!(!sized.is_empty(), "{template} sizes no crate");
    let mut wanted = [&sized[..], &SIZED_CRATES_NOT_IN_A_NEW_APP].concat();
    wanted.sort_unstable();
    assert_eq!(
        sized_crates(&workspace_text),
        wanted,
        "Cargo.toml sizes these crates; {template} and SIZED_CRATES_NOT_IN_A_NEW_APP name the \
         second list"
    );
    for name in sized {
        let header = format!("[profile.release.package.{name}]");
        assert_eq!(
            section(template, &template_text, &header),
            section("Cargo.toml", &workspace_text, &header),
            "{template}: {header} differs from Cargo.toml's"
        );
    }
}

/// `doctor`'s Windows rows say that an app draws with Direct3D 11 first, as the Windows host's order
/// does.
#[test]
fn doctor_names_the_windows_renderers() {
    let host = source("crates/framebind-windows/src/backend_choice/mod.rs");
    let order = host
        .split_once("const DIRECT3D_FIRST: &[BackendChoice] = &[")
        .and_then(|(_, rest)| rest.split_once("];"))
        .map(|(names, _)| names.split_whitespace().collect::<Vec<_>>());
    let direct3d_then_vulkan = [
        "BackendChoice::Direct3D11,",
        "BackendChoice::Vulkan,",
        "BackendChoice::Warp,",
    ];
    let doctor = "crates/framebind-cli/src/doctor/windows.rs";
    assert!(source(doctor).contains("an app draws with Direct3D 11 first"));
    assert_eq!(
        order.as_deref(),
        Some(&direct3d_then_vulkan[..]),
        "{doctor}: its sentences name another order than the Windows host's"
    );
}

/// The app `framebind create app --offline` writes into a new temporary folder, so a test reads
/// the bytes the binary embeds. The folder is removed when the first value drops.
fn written_app(name: &str) -> (TempFolder, PathBuf) {
    let folder = TempFolder::new(name);
    let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
        .args(["create", "app", "--offline"])
        .current_dir(&folder.path)
        .env("PATH", "")
        .output()
        .expect("the framebind binary runs");
    assert!(output.status.success(), "framebind create exits 0");
    let app = folder.path.join("app");
    (folder, app)
}

/// The bytes of `relative` in the folder `root`, naming the file when it cannot be read.
fn bytes_of(root: &Path, relative: &str) -> Vec<u8> {
    let path = root.join(relative);
    match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => panic!("{relative}: cannot be read in the written app: {error}"),
    }
}

/// The template's four Gradle wrapper files are copies of the framework's own: a wrapper
/// upgraded in `android/` and not in the template fails here, naming the file.
#[test]
fn wrapper_files_are_byte_equal() {
    let (_folder, app) = written_app("pins-wrapper");
    for file in [
        "gradlew",
        "gradlew.bat",
        "gradle/wrapper/gradle-wrapper.jar",
        "gradle/wrapper/gradle-wrapper.properties",
    ] {
        let template = bytes_of(&app, &format!("android/{file}"));
        let source = framework_root().join("android").join(file);
        let original = std::fs::read(&source)
            .unwrap_or_else(|error| panic!("android/{file}: cannot be read: {error}"));
        assert!(
            template == original,
            "android/{file}: the template's copy differs from the framework's"
        );
    }
}

#[test]
fn embedded_gradlew_has_no_carriage_return() {
    let (_folder, app) = written_app("pins-lf");
    let script = bytes_of(&app, "android/gradlew");
    assert!(!script.is_empty(), "android/gradlew is empty");
    assert!(
        !script.contains(&b'\r'),
        "android/gradlew holds a carriage return"
    );
}

#[test]
fn embedded_gradlew_bat_lines_end_crlf() {
    let (_folder, app) = written_app("pins-crlf");
    let batch = bytes_of(&app, "android/gradlew.bat");
    assert!(batch.contains(&b'\n'), "android/gradlew.bat has no lines");
    for (at, byte) in batch.iter().enumerate() {
        match byte {
            b'\n' => assert!(at > 0 && batch[at - 1] == b'\r', "a line ends in a bare LF"),
            b'\r' => assert_eq!(batch.get(at + 1), Some(&b'\n'), "a bare CR in the file"),
            _ => {}
        }
    }
}

/// `.gitattributes` keeps the template's bytes as they are on every checkout: later lines win
/// in Git, so the `.bat` and `.jar` lines come after the folder's `eol=lf`.
#[test]
fn repository_attributes_keep_the_template_bytes() {
    let attributes = std::fs::read_to_string(framework_root().join(".gitattributes"))
        .expect(".gitattributes is read");
    let lines: Vec<&str> = attributes.lines().map(str::trim).collect();
    let position = |wanted: &str| {
        lines
            .iter()
            .position(|line| *line == wanted)
            .unwrap_or_else(|| panic!(".gitattributes lacks the line `{wanted}`"))
    };
    let templates = "crates/framebind-cli/src/create/templates";
    let folder = position(&format!("{templates}/** text eol=lf"));
    for later in [
        format!("{templates}/android/gradlew.bat -text"),
        format!("{templates}/**/*.jar binary"),
    ] {
        assert!(
            position(&later) > folder,
            "`{later}` comes before the folder's line"
        );
    }
    for line in [
        "android/gradlew text eol=lf",
        "android/gradlew.bat -text",
        "android/gradle/wrapper/*.jar binary",
        "android/gradle/wrapper/gradle-wrapper.properties text eol=lf",
    ] {
        position(line);
    }
}

// --- The Apple shell's copy -----------------------------------------------------------------
// `apple/FramebindHost/` is the shell every Apple app compiles in. The tool carries a copy of it
// (`framebind create` writes it into a new app), and the copy is the same bytes: a change to the
// shell that is not copied fails here, naming the file.

/// The shell, below the framework's root.
const SHELL_SOURCE: &str = "apple/FramebindHost";

/// The copy of the shell inside the tool's templates, below the framework's root.
const SHELL_COPY: &str = "crates/framebind-cli/src/create/templates/apple/FramebindHost";

/// The one file of the copy with no counterpart in the shell: the stamp that holds the tool's
/// version, which `create` writes beside the shell and `build` compares with its own version.
const SHELL_STAMP: &str = "VERSION";

/// The shell's files are the same bytes in both places; this is what a failure tells the one who
/// changed the shell.
const SHELL_ADVICE: &str = "copy apple/FramebindHost into the template when you change it \
     (crates/framebind-cli/src/create/templates/apple/FramebindHost)";

/// Every file below `root`, by its path relative to `root` with `/` between the names, and its
/// bytes. A Mac's `.DS_Store` is not part of the shell and is left out.
fn files_under(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    collect_files(root, "", &mut files);
    files
}

fn collect_files(folder: &Path, prefix: &str, files: &mut BTreeMap<String, Vec<u8>>) {
    let entries = fs::read_dir(folder)
        .unwrap_or_else(|error| panic!("{}: cannot be read: {error}", folder.display()));
    for entry in entries {
        let entry = entry.expect("a folder entry reads");
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".DS_Store" {
            continue;
        }
        let path = entry.path();
        let relative = format!("{prefix}{name}");
        if path.is_dir() {
            collect_files(&path, &format!("{relative}/"), files);
        } else {
            let bytes = fs::read(&path)
                .unwrap_or_else(|error| panic!("{relative}: cannot be read: {error}"));
            files.insert(relative, bytes);
        }
    }
}

/// One line for each file that is not the same in the shell at `source` and its copy at `copy`:
/// a file whose bytes differ, a file only the shell has and a file only the copy has. The stamp
/// is the copy's own file and is left out of the comparison.
fn shell_drift(source: &Path, copy: &Path) -> Vec<String> {
    let source = files_under(source);
    let mut copy = files_under(copy);
    copy.remove(SHELL_STAMP);
    let mut lines = Vec::new();
    for (name, bytes) in &source {
        match copy.get(name) {
            None => lines.push(format!("{name}: only in {SHELL_SOURCE}")),
            Some(copied) if copied != bytes => {
                lines.push(format!("{name}: differs from the template's copy"));
            }
            Some(_) => {}
        }
    }
    for name in copy.keys().filter(|name| !source.contains_key(*name)) {
        lines.push(format!("{name}: only in the template's copy"));
    }
    lines
}

/// The failure text for the lines of [`shell_drift`].
fn shell_drift_message(lines: &[String]) -> String {
    format!("{}\n{SHELL_ADVICE}", lines.join("\n"))
}

#[test]
fn the_shell_copy_is_byte_equal() {
    let root = framework_root();
    let lines = shell_drift(&root.join(SHELL_SOURCE), &root.join(SHELL_COPY));
    assert!(lines.is_empty(), "{}", shell_drift_message(&lines));
}

#[test]
fn the_shell_stamp_holds_the_workspace_version() {
    let stamp = fs::read(framework_root().join(SHELL_COPY).join(SHELL_STAMP))
        .unwrap_or_else(|error| panic!("{SHELL_COPY}/{SHELL_STAMP}: cannot be read: {error}"));
    assert_eq!(
        stamp,
        format!("{}\n", pin("framebind")).into_bytes(),
        "{SHELL_COPY}/{SHELL_STAMP} is the workspace version and one line feed"
    );
}

/// Two folders, `shell` and `copy`, each holding the files `(name, bytes)` of its list.
fn shell_folders(
    name: &str,
    shell: &[(&str, &[u8])],
    copy: &[(&str, &[u8])],
) -> (TempFolder, PathBuf, PathBuf) {
    let folder = TempFolder::new(name);
    let place = |side: &str, files: &[(&str, &[u8])]| {
        let root = folder.path.join(side);
        fs::create_dir_all(&root).expect("the side's folder is created");
        for (file, bytes) in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().expect("a parent")).expect("the folder is created");
            fs::write(&path, bytes).expect("the file is written");
        }
        root
    };
    let (shell, copy) = (place("shell", shell), place("copy", copy));
    (folder, shell, copy)
}

#[test]
fn equal_folders_do_not_drift() {
    let files: &[(&str, &[u8])] = &[("Sources/A.swift", b"a"), ("Sources/B/C.swift", b"c")];
    let (_folder, shell, copy) = shell_folders("drift-equal", files, files);
    assert_eq!(shell_drift(&shell, &copy), Vec::<String>::new());
}

#[test]
fn a_changed_byte_names_its_file() {
    let (_folder, shell, copy) = shell_folders(
        "drift-byte",
        &[("Sources/A.swift", b"a"), ("Sources/B/C.swift", b"cc")],
        &[("Sources/A.swift", b"a"), ("Sources/B/C.swift", b"cd")],
    );
    assert_eq!(
        shell_drift(&shell, &copy),
        ["Sources/B/C.swift: differs from the template's copy"]
    );
}

#[test]
fn a_file_only_in_the_shell_is_named() {
    let (_folder, shell, copy) = shell_folders(
        "drift-shell-only",
        &[("Sources/A.swift", b"a"), ("Sources/New.swift", b"n")],
        &[("Sources/A.swift", b"a")],
    );
    assert_eq!(
        shell_drift(&shell, &copy),
        ["Sources/New.swift: only in apple/FramebindHost"]
    );
}

#[test]
fn a_file_only_in_the_copy_is_named() {
    let (_folder, shell, copy) = shell_folders(
        "drift-copy-only",
        &[("Sources/A.swift", b"a")],
        &[("Sources/A.swift", b"a"), ("Sources/Old.swift", b"o")],
    );
    assert_eq!(
        shell_drift(&shell, &copy),
        ["Sources/Old.swift: only in the template's copy"]
    );
}

#[test]
fn only_the_copys_stamp_is_exempt() {
    let (_folder, shell, copy) = shell_folders(
        "drift-stamp",
        &[("Sources/A.swift", b"a")],
        &[("Sources/A.swift", b"a"), (SHELL_STAMP, b"0.1.0\n")],
    );
    assert_eq!(shell_drift(&shell, &copy), Vec::<String>::new());
    // A stamp in the shell is no stamp: it is a file the copy lacks, and another file named the
    // same in a folder is not the stamp either.
    let (_folder, shell, copy) = shell_folders(
        "drift-stamp-shell",
        &[("Sources/A.swift", b"a"), (SHELL_STAMP, b"0.1.0\n")],
        &[("Sources/A.swift", b"a"), (SHELL_STAMP, b"0.1.0\n")],
    );
    assert_eq!(
        shell_drift(&shell, &copy),
        [format!("{SHELL_STAMP}: only in apple/FramebindHost")]
    );
    let (_folder, shell, copy) = shell_folders(
        "drift-stamp-nested",
        &[("Sources/A.swift", b"a")],
        &[("Sources/A.swift", b"a"), ("Sources/VERSION", b"0.1.0\n")],
    );
    assert_eq!(
        shell_drift(&shell, &copy),
        ["Sources/VERSION: only in the template's copy"]
    );
}

#[test]
fn a_finder_file_is_not_part_of_the_shell() {
    let (_folder, shell, copy) = shell_folders(
        "drift-finder",
        &[("Sources/A.swift", b"a"), ("Sources/.DS_Store", b"1")],
        &[("Sources/A.swift", b"a"), (".DS_Store", b"2")],
    );
    assert_eq!(shell_drift(&shell, &copy), Vec::<String>::new());
}

#[test]
fn a_drift_failure_tells_what_to_do() {
    let message = shell_drift_message(&["Common/A.swift: only in apple/FramebindHost".to_owned()]);
    assert!(
        message.starts_with("Common/A.swift: only in apple/FramebindHost\n"),
        "{message}"
    );
    assert!(
        message.contains("copy apple/FramebindHost into the template when you change it"),
        "{message}"
    );
}

// --- The Apple app's files copied from the gallery -------------------------------------------
// `create` writes the asset catalog and the privacy manifest of the gallery as the app's own
// starting point: the catalog's `Contents.json` files as they are, and the manifest with the
// framework's entries between two marker comments.

/// The gallery's copy of an Apple app file.
fn gallery_file(relative: &str) -> String {
    fs::read_to_string(framework_root().join("apple/Gallery").join(relative))
        .unwrap_or_else(|error| panic!("apple/Gallery/{relative}: cannot be read: {error}"))
}

#[test]
fn the_icon_set_lists_match_the_gallerys() {
    for relative in [
        "Assets.xcassets/Contents.json",
        "Assets.xcassets/AppIcon.appiconset/Contents.json",
    ] {
        assert_eq!(
            fs::read_to_string(framework_root().join(format!(
                "crates/framebind-cli/src/create/templates/apple/App/{relative}"
            )))
            .expect("the template's file is read"),
            gallery_file(relative),
            "{relative}: copy apple/Gallery/{relative} into the template"
        );
    }
}

#[test]
fn the_privacy_manifest_holds_the_gallerys_entries() {
    let template = fs::read_to_string(
        framework_root()
            .join("crates/framebind-cli/src/create/templates/apple/App/PrivacyInfo.xcprivacy"),
    )
    .expect("the template's manifest is read");
    let begin = template
        .find("<!-- Framebind: begin.")
        .expect("a begin marker");
    let from = begin + template[begin..].find('\n').expect("a line end") + 1;
    let end = template
        .find("\t\t<!-- Framebind: end.")
        .expect("an end marker");
    let gallery = gallery_file("PrivacyInfo.xcprivacy");
    let list = gallery
        .find("<key>NSPrivacyAccessedAPITypes</key>\n\t<array>\n")
        .expect("the gallery's API list");
    let entries_from = list + "<key>NSPrivacyAccessedAPITypes</key>\n\t<array>\n".len();
    let entries_to = gallery[entries_from..]
        .find("\n\t</array>")
        .map(|at| entries_from + at + 1)
        .expect("the list ends");
    assert_eq!(
        &template[from..end],
        &gallery[entries_from..entries_to],
        "the template's framework entries differ from apple/Gallery/PrivacyInfo.xcprivacy: copy \
         them into crates/framebind-cli/src/create/templates/apple/App/PrivacyInfo.xcprivacy"
    );
}

/// The folders of `plugins/` that the workspace names as members, each with its crate's name, but
/// for the crates that are not published.
fn published_plugin_crates() -> BTreeMap<String, String> {
    let workspace = source("Cargo.toml");
    let mut found = BTreeMap::new();
    for member in workspace
        .lines()
        .filter_map(|line| line.trim().strip_prefix('"')?.strip_suffix("\","))
        .filter(|member| member.starts_with("plugins/"))
    {
        let file = format!("{member}/Cargo.toml");
        let package = section(&file, &source(&file), "[package]")
            .unwrap_or_else(|message| panic!("{message}"));
        if package.iter().any(|line| line.starts_with("publish")) {
            continue;
        }
        let name = package
            .iter()
            .find_map(|line| line.strip_prefix("name = \"")?.strip_suffix('"'))
            .unwrap_or_else(|| panic!("{file}: no name"));
        found.insert(name.to_owned(), member.to_owned());
    }
    found
}

/// The crates `add` knows a plugin by.
fn crates_of(plugin: &Plugin) -> Vec<String> {
    let mut crates = vec![plugin.rust.to_owned()];
    for (half, suffix) in [(&plugin.apple, "apple"), (&plugin.desktop, "desktop")] {
        if let Some(half) = half {
            let name = format!("{}-{suffix}", plugin.rust);
            assert!(
                half.value
                    .starts_with(&format!("{}::", name.replace('-', "_"))),
                "{name}: its line registers a half of another crate"
            );
            assert!(half.note.is_empty() || half.note.ends_with('\n'), "{name}");
            crates.push(name);
        }
    }
    crates
}

#[test]
fn add_knows_every_published_plugin_and_no_other() {
    let published: Vec<String> = published_plugin_crates().into_keys().collect();
    assert!(published.len() >= 14, "{published:?}");
    let mut known: Vec<String> = PLUGINS.iter().flat_map(crates_of).collect();
    known.sort();
    assert_eq!(
        known, published,
        "left what crates/framebind-cli/src/add/plugins.rs has, right the published plugins of the \
         workspace: give each its row, with the lines its README shows"
    );
}

#[test]
fn add_names_each_kotlin_half_as_its_module_and_readme_do() {
    let folders = published_plugin_crates();
    for plugin in &PLUGINS {
        let rust = plugin.rust;
        let half = &plugin.kotlin;
        let folder = folders[rust].strip_suffix("/rust").expect("a Rust half");
        source(&format!(
            "{folder}/android/src/main/java/{}.kt",
            half.class.replace('.', "/")
        ));
        let manifest = source(&format!("{folder}/android/src/main/AndroidManifest.xml"));
        let requested: Vec<&str> = manifest
            .split("<uses-permission")
            .skip(1)
            .map(|rest| rest.split('"').nth(1).expect("a permission's name"))
            .collect();
        assert_eq!(half.permissions, requested, "{rust}: its permissions");
        assert!(half.note.is_empty() || half.note.ends_with('\n'), "{rust}");
        // Not through `source`: a heading's `#` is no comment here.
        let readme = fs::read_to_string(framework_root().join(format!("{folder}/rust/README.md")))
            .expect("the plugin's README is read");
        let library = rust.strip_prefix("framebind-").expect("our own name");
        let simple = half.class.rsplit('.').next().expect("a class name");
        let mut lines = vec![
            format!("implementation(\"dev.framebind:{library}:<version>\")"),
            format!("plugin.{rust}.module = dev.framebind:{library}"),
            format!("plugin.{rust}.class = {}", half.class),
            format!("`{simple}{}`", half.arguments),
        ];
        lines.extend(
            half.permissions
                .iter()
                .map(|name| format!("permission.{name} = true")),
        );
        for line in lines {
            assert!(readme.contains(&line), "{rust}: its README lacks {line}");
        }
    }
}
