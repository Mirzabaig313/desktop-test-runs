//! The template-builds test: `framebind create` writes an app, and its Rust half builds and
//! tests against this repository's crates, for the development machine (`cargo test`), for
//! Android (`cargo ndk`, arm64-v8a) and, on a Mac, for the Mac (`cargo build` of the Apple crate
//! for `aarch64-apple-darwin`). The Gradle half is proved by the exit test on the tool; the
//! Swift shell and the Apple bundle are not built here.
//!
//! Ignored by default: a cold run compiles the framework twice and takes minutes. Run it with
//! `cargo test -p framebind-cli --test template -- --ignored` after a change to the template.
//! It builds what the repository holds now, so while another change to a crate it names is
//! unfinished, a failure from that crate's state is that change's.
//!
//! Offline throughout: every third-party crate is read from the local registry cache, which the
//! framework's own builds fill, and a cache miss fails the test. The released framework crates
//! have no registry release to resolve, so `--config 'patch.crates-io.<crate>.path=...'` lines (checked:
//! they work for a crate absent from the registry) point each at this repository, for each
//! framework crate the template names and for the adapter that `framebind-android` takes from
//! `vendor/`. A `[patch]` applies only in the workspace that declares it, so the lines are
//! arguments of each command, never part of the generated app. Nothing is downloaded and no
//! tool is installed: `RUSTUP_AUTO_INSTALL=0`.
//!
//! The target folder is `<framework>/target/sdk-template`: two runs at once share it, and one
//! run's cleanup would delete the other's build, so run it once at a time.

mod support;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use support::TempFolder;

/// How many lines of a failed step's standard error the failure message keeps.
const ERROR_TAIL_LINES: usize = 40;

/// The framework's root folder (`framebind/`), two folders above this crate.
fn framework_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the framework's folder exists")
}

/// A folder removed with what it holds when this drops, so a failed run frees the disk too.
struct RemovedOnDrop(PathBuf);

impl Drop for RemovedOnDrop {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

/// `path` as a TOML basic string, for a `--config` value.
fn toml_string(path: &Path) -> String {
    let text = path.to_str().expect("the path is UTF-8");
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The value of the `framebind --version` line that starts with `label`.
fn pin(label: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
        .arg("--version")
        .output()
        .expect("the framebind binary runs");
    String::from_utf8(output.stdout)
        .expect("--version prints UTF-8")
        .lines()
        .find_map(|line| line.strip_prefix(label)?.strip_prefix(' '))
        .unwrap_or_else(|| panic!("framebind --version prints no `{label}` line"))
        .to_owned()
}

/// The framework crates the generated workspace pins, from its `[workspace.dependencies]`.
fn named_framework_crates(workspace_manifest: &str) -> Vec<String> {
    let mut names: Vec<String> = workspace_manifest
        .lines()
        .filter_map(|line| line.strip_prefix("framebind-")?.split_once(" = ")?.0.into())
        .map(|name: &str| format!("framebind-{name}"))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// One `--config` argument pair per patched crate: each framework crate the template names, at
/// `crates/<name>`, and the Android accessibility adapter at `vendor/accesskit_android` (as
/// `../mobile/Cargo.toml` patches it, until `framebind-android` takes it from the framework's
/// own crate and no line is needed).
fn patch_arguments(workspace_manifest: &str) -> Vec<String> {
    let root = framework_root();
    let mut patched: Vec<(String, PathBuf)> = named_framework_crates(workspace_manifest)
        .into_iter()
        .map(|name| {
            let folder = root.join("crates").join(&name);
            (name, folder)
        })
        .collect();
    patched.push((
        "accesskit_android".to_owned(),
        root.join("vendor/accesskit_android"),
    ));
    let mut arguments = Vec::new();
    for (name, folder) in patched {
        assert!(folder.is_dir(), "{name}: no crate at the patched path");
        arguments.push("--config".to_owned());
        arguments.push(format!(
            "patch.crates-io.{name}.path={}",
            toml_string(&folder)
        ));
    }
    arguments
}

/// The NDK the Gradle plugin builds with: `ANDROID_NDK_HOME`, else the pinned version under the
/// SDK that `ANDROID_HOME` or the default folder holds.
fn ndk_home() -> PathBuf {
    if let Some(home) = std::env::var_os("ANDROID_NDK_HOME") {
        return PathBuf::from(home);
    }
    let version = pin("ndk");
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let candidates = std::env::var_os("ANDROID_HOME")
        .map(PathBuf::from)
        .into_iter()
        .chain(
            home.into_iter()
                .flat_map(|home| [home.join("Library/Android/sdk"), home.join("Android/Sdk")]),
        );
    for sdk in candidates {
        let ndk = sdk.join("ndk").join(&version);
        if ndk.is_dir() {
            return ndk;
        }
    }
    panic!("the NDK {version} is not installed: set ANDROID_HOME or ANDROID_NDK_HOME");
}

/// The standard error's last lines, for a failure message.
fn error_tail(output: &Output) -> String {
    let error = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = error.lines().collect();
    lines[lines.len().saturating_sub(ERROR_TAIL_LINES)..].join("\n")
}

/// The cargo the test runs under (`CARGO` is set for a test run), else the one on `PATH`.
fn cargo() -> PathBuf {
    std::env::var_os("CARGO").map_or_else(|| PathBuf::from("cargo"), PathBuf::from)
}

/// A cargo command for the generated app: its folder, the target folder of this test, and no
/// download, tool installation or inherited compiler flag.
fn cargo_in(app: &Path, target: &Path) -> Command {
    let mut command = Command::new(cargo());
    command
        .current_dir(app)
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_INCREMENTAL", "0")
        .env("RUSTUP_AUTO_INSTALL", "0")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("CARGO_BUILD_TARGET");
    command
}

/// Runs `command` and fails naming `step`, with the tail of its standard error.
fn succeed(step: &str, command: &mut Command) {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("{step}: cannot start: {error}"));
    assert!(
        output.status.success(),
        "{step}: {}\n{}",
        output.status,
        error_tail(&output)
    );
}

#[test]
#[ignore = "builds the framework twice: run with --ignored after a template change"]
fn the_generated_app_builds_and_tests() {
    let folder = TempFolder::new("template");
    let target = framework_root().join("target/sdk-template");
    let _target_removed = RemovedOnDrop(target.clone());
    let mut create = Command::new(env!("CARGO_BIN_EXE_framebind"));
    create
        .args(["create", "hello", "--offline"])
        .current_dir(&folder.path)
        .env("PATH", "");
    succeed("framebind create", &mut create);
    let app = folder.path.join("hello");
    let manifest = std::fs::read_to_string(app.join("Cargo.toml")).expect("the workspace file");
    let patches = patch_arguments(&manifest);

    let mut lock = cargo_in(&app, &target);
    lock.args(["generate-lockfile", "--offline"]).args(&patches);
    succeed("cargo generate-lockfile", &mut lock);

    let mut test = cargo_in(&app, &target);
    test.args(["test", "--offline"]).args(&patches);
    succeed("cargo test", &mut test);

    let mut build = cargo_in(&app, &target);
    build
        .env("ANDROID_NDK_HOME", ndk_home())
        .args(["ndk", "-t", "arm64-v8a", "--platform", &pin("min-sdk")])
        .args(["build", "--offline"])
        .args(&patches);
    succeed("cargo ndk build", &mut build);
    let library = target.join("aarch64-linux-android/debug/libhello_android.so");
    assert!(library.is_file(), "the build wrote no libhello_android.so");

    if cfg!(target_os = "macos") {
        let mut apple = cargo_in(&app, &target);
        apple
            .args(["build", "--offline", "--target", "aarch64-apple-darwin"])
            .args(["-p", "hello-apple"])
            .args(&patches);
        succeed("cargo build of the Apple crate", &mut apple);
        let archive = target.join("aarch64-apple-darwin/debug/libhello_apple.a");
        assert!(archive.is_file(), "the build wrote no libhello_apple.a");
    }
}
