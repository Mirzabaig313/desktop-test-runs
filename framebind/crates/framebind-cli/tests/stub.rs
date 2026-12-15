//! The real binary end to end on shell stubs of the tools, on a `PATH` the test controls, as
//! `scripts/build-android-test.sh` does. Unix only: on Windows a stub must be a `.exe`, so lane
//! K's Windows job runs the tool on real tools instead.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod support;

use support::TempFolder;

/// Writes `text` to `path` with its parents.
fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("the folder is created");
    fs::write(path, text).expect("the file is written");
}

/// Writes a shell stub that runs `body`; stubs use shell builtins only, since `PATH` holds
/// nothing but the stub folder.
fn stub(path: &Path, body: &str) {
    write(path, &format!("#!/bin/sh\n{body}\n"));
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("the stub runs");
}

/// A machine of stubs: rustup, cargo, cargo-ndk, java and adb in `bin`, and an SDK with every
/// package but the NDK.
fn stub_machine(root: &Path) -> (PathBuf, PathBuf) {
    let bin = root.join("bin");
    let sdk = root.join("sdk");
    stub(
        &bin.join("rustup"),
        r#"case "$1" in
--version) echo "rustup 1.29.3 (stub)" ;;
toolchain) echo "1.100.1-aarch64-apple-darwin (default)" ;;
target) echo "aarch64-linux-android"; echo "x86_64-linux-android" ;;
*) exit 1 ;;
esac"#,
    );
    stub(
        &bin.join("cargo"),
        r#"if [ "$1" = ndk ] && [ "$2" = --version ]; then echo "cargo-ndk 4.1.2"; exit 0; fi
exit 1"#,
    );
    stub(&bin.join("cargo-ndk"), "exit 0");
    stub(
        &bin.join("java"),
        r#"echo 'openjdk version "17.0.2" 2022-01-18' >&2"#,
    );
    stub(
        &sdk.join("platform-tools").join("adb"),
        r#"if [ "$1" = devices ]; then echo "List of devices attached"; echo; exit 0; fi
exit 1"#,
    );
    write(
        &sdk.join("platform-tools").join("source.properties"),
        "Pkg.Revision=36.0.0\n",
    );
    write(
        &sdk.join("platforms/android-36/source.properties"),
        "Pkg.Revision=2\n",
    );
    write(
        &sdk.join("build-tools/36.0.0/source.properties"),
        "Pkg.Revision=36.0.0\n",
    );
    write(&sdk.join("licenses/android-sdk-license"), "\n");
    stub(&sdk.join("cmdline-tools/latest/bin/sdkmanager"), "exit 1");
    (bin, sdk)
}

fn doctor(root: &Path, bin: &Path, sdk: &Path) -> Output {
    doctor_in(root, root, bin, sdk, &[])
}

/// Runs `framebind doctor --offline` and `extra` in `folder`, with `HOME` at `root`.
fn doctor_in(root: &Path, folder: &Path, bin: &Path, sdk: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_framebind"))
        .args(["doctor", "--offline"])
        .args(extra)
        .current_dir(folder)
        .env("PATH", bin)
        .env("HOME", root)
        .env("ANDROID_HOME", sdk)
        .env_remove("JAVA_HOME")
        .env_remove("ANDROID_SERIAL")
        .output()
        .expect("the framebind binary runs")
}

#[test]
fn doctor_reports_a_missing_ndk_end_to_end() {
    let folder = TempFolder::new("doctor");
    let (bin, sdk) = stub_machine(&folder.path);
    let output = doctor(&folder.path, &bin, &sdk);
    let report = String::from_utf8(output.stdout).expect("the report is UTF-8");
    let error = String::from_utf8(output.stderr).expect("the error is UTF-8");
    assert_eq!(output.status.code(), Some(2), "{report}{error}");
    assert!(
        report.contains("\n     fix: sdkmanager \"ndk;30.0.16248370\"\n"),
        "{report}"
    );
    assert!(report.contains("ok   cargo-ndk: 4.1.2\n"), "{report}");
    assert!(report.contains("ok   JDK: 17\n"), "{report}");
    assert!(report.contains("warn device: none connected"), "{report}");
    assert!(
        !report.contains(&*folder.path.to_string_lossy()),
        "{report}"
    );
    assert_eq!(
        error,
        "1 check of framebind doctor failed; the fix is under it\n"
    );
}

#[test]
fn fix_is_announced_as_not_in_this_build() {
    let folder = TempFolder::new("fix");
    let (bin, sdk) = stub_machine(&folder.path);
    let output = doctor_in(&folder.path, &folder.path, &bin, &sdk, &["--fix"]);
    let error = String::from_utf8(output.stderr).expect("the error is UTF-8");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        error.starts_with(
            "framebind doctor --fix is not in this build; run the fix lines above yourself\n"
        ),
        "{error}"
    );
}

#[test]
fn a_missing_workspace_runs_no_tool_in_it() {
    let folder = TempFolder::new("workspace");
    let (bin, sdk) = stub_machine(&folder.path);
    let app = folder.path.join("app");
    write(
        &app.join("framebind-app.properties"),
        "app.android.id = com.example.hello\napp.android.project = .\n\
         app.rust.workspace = gone\n",
    );
    let output = doctor_in(&folder.path, &app, &bin, &sdk, &[]);
    let report = String::from_utf8(output.stdout).expect("the report is UTF-8");
    assert_eq!(output.status.code(), Some(2), "{report}");
    assert!(report.contains("ok   rustup: 1.29.3\n"), "{report}");
    assert!(report.contains("ok   JDK: 17\n"), "{report}");
    assert!(
        report.contains(
            "fail app manifest: the folder app.rust.workspace names in \
             framebind-app.properties does not exist\n"
        ),
        "{report}"
    );
}

// --- build -------------------------------------------------------------------------------------
// The cases of `scripts/build-android-test.sh` that apply to an app root. The stubs log their
// folder and arguments as `<folder> | <arguments>`; `GRADLE_EXIT`, `ZIPALIGN_EXIT` and
// `ZIPALIGN_OUT` set the stub Gradle's and zipalign's answers, `ADB_DEVICES` and `ADB_ABI` the
// stub adb's.

/// The manifest of the script's test apps: the Gradle root and the workspace beside the
/// manifest's folder.
const BUILD_MANIFEST: &str = "app.android.id = dev.framebind.example\n\
                              app.android.project = ../android\n\
                              app.rust.workspace = ..\n\
                              app.rust.crate = example-app-android\n";

/// A machine for `build`: stub cargo in `bin`, an SDK with stub zipalign and adb, and the log
/// folder. Its root is canonical, as the tool's current folder reads it (`/private/var` on
/// macOS).
struct BuildMachine {
    _folder: TempFolder,
    root: PathBuf,
    bin: PathBuf,
    sdk: PathBuf,
    log: PathBuf,
}

impl BuildMachine {
    fn new(name: &str) -> Self {
        let folder = TempFolder::new(name);
        let root = fs::canonicalize(&folder.path).expect("the folder exists");
        let bin = root.join("bin");
        let sdk = root.join("sdk");
        let log = root.join("log");
        fs::create_dir_all(&log).expect("the log folder is created");
        let version = env!("CARGO_PKG_VERSION");
        stub(
            &bin.join("cargo"),
            &format!(
                r#"echo "$PWD | $*" >>"$STUB_LOG/cargo"
if [ "$1" = pkgid ]; then echo "path+file:///x#framebind-android@{version}"; fi
exit 0"#
            ),
        );
        stub(
            &sdk.join("build-tools/36.0.0/zipalign"),
            r#"echo "$PWD | $*" >>"$STUB_LOG/zipalign"
if [ -n "${ZIPALIGN_OUT:-}" ]; then echo "$ZIPALIGN_OUT"; fi
exit "${ZIPALIGN_EXIT:-0}""#,
        );
        stub(
            &sdk.join("platform-tools/adb"),
            r#"echo "$PWD | $*" >>"$STUB_LOG/adb"
case "$1" in
devices) echo "List of devices attached"; printf '%b' "$ADB_DEVICES" ;;
-s) echo "$ADB_ABI" ;;
*) exit 1 ;;
esac"#,
        );
        Self {
            _folder: folder,
            root,
            bin,
            sdk,
            log,
        }
    }

    /// Writes an app as the script's test does: a Gradle root at `<name>/android` with its
    /// settings, build file and stub wrapper, a workspace at `<name>` with its lock, and the
    /// manifest `<name>/app/framebind-app.properties` with `extra` lines.
    fn app(&self, name: &str, extra: &str) -> PathBuf {
        let app = self.root.join(name);
        write(
            &app.join("app/framebind-app.properties"),
            &format!("{BUILD_MANIFEST}{extra}"),
        );
        write(&app.join("android/settings.gradle.kts"), "");
        write(
            &app.join("android/build.gradle.kts"),
            &format!(
                "plugins {{\n    id(\"dev.framebind.app\") version \"{}\"\n}}\n",
                env!("CARGO_PKG_VERSION")
            ),
        );
        stub(
            &app.join("android/gradlew"),
            r#"echo "$PWD | $*" >>"$STUB_LOG/gradle"
exit "${GRADLE_EXIT:-0}""#,
        );
        write(&app.join("Cargo.toml"), "");
        write(&app.join("Cargo.lock"), "");
        app
    }

    /// Runs `framebind build` with `arguments` in `folder`, after clearing the logs, with the
    /// variables `extra`.
    fn build(&self, folder: &Path, arguments: &[&str], extra: &[(&str, &str)]) -> BuildRun {
        for name in ["cargo", "gradle", "zipalign", "adb"] {
            drop(fs::remove_file(self.log.join(name)));
        }
        let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
            .arg("build")
            .args(arguments)
            .current_dir(folder)
            .env("PATH", &self.bin)
            .env("HOME", &self.root)
            .env("ANDROID_HOME", &self.sdk)
            .env("STUB_LOG", &self.log)
            .env_remove("ANDROID_SERIAL")
            .envs(extra.iter().copied())
            .output()
            .expect("the framebind binary runs");
        BuildRun {
            code: output.status.code(),
            out: String::from_utf8(output.stdout).expect("UTF-8"),
            err: String::from_utf8(output.stderr).expect("UTF-8"),
            log: self.log.clone(),
        }
    }
}

struct BuildRun {
    code: Option<i32>,
    out: String,
    err: String,
    log: PathBuf,
}

impl BuildRun {
    /// The lines stub `name` logged; empty when it never ran.
    fn log_of(&self, name: &str) -> String {
        fs::read_to_string(self.log.join(name)).unwrap_or_default()
    }

    fn assert_no_build(&self, case: &str) {
        assert_eq!(self.log_of("cargo"), "", "{case}: cargo ran");
        assert_eq!(self.log_of("gradle"), "", "{case}: Gradle ran");
    }
}

/// An empty file at `path`: the stub Gradle builds nothing.
fn make_apk(path: &Path) {
    write(path, "");
}

#[test]
fn build_release_matches_the_script_end_to_end() {
    let machine = BuildMachine::new("build-release");
    let good = machine.app("good", "");
    let apk = good.join("android/app/build/outputs/apk/release/app-release.apk");
    make_apk(&apk);
    let run = machine.build(
        &good.join("app"),
        &["release", "--abi", "x86_64", "--allow-screenshots"],
        &[],
    );
    assert_eq!(run.code, Some(0), "{}", run.err);
    let workspace = good.display();
    assert_eq!(
        run.log_of("cargo"),
        format!(
            "{workspace} | fetch --locked\n{workspace} | pkgid --locked --offline \
             framebind-android\n"
        )
    );
    // The script's line, `-p <root>` less: the root is the wrapper's working folder.
    assert_eq!(
        run.log_of("gradle"),
        format!(
            "{} | -Pframebind.allowScreenshots=true -Pframebind.abis=x86_64 assembleRelease\n",
            good.join("android").display()
        )
    );
    assert_eq!(
        run.log_of("zipalign"),
        format!(
            "{} | -c -P 16 -v 4 {}\n",
            good.join("app").display(),
            apk.display()
        )
    );
    assert_eq!(run.out, format!("APK: {}\n", apk.display()));
    assert_eq!(run.err, "");
}

#[test]
fn build_refusals_run_no_tool_end_to_end() {
    let machine = BuildMachine::new("build-refusals");
    let empty = machine.root.join("empty");
    fs::create_dir_all(&empty).expect("created");
    let no_settings = machine.app("no-settings", "");
    fs::remove_file(no_settings.join("android/settings.gradle.kts")).expect("removed");
    let no_workspace = machine.app("no-workspace", "");
    fs::remove_file(no_workspace.join("Cargo.toml")).expect("removed");
    let bad_module = machine.app("bad-module", "app.android.module = app\n");
    let good = machine.app("good", "");
    let cases: [(&str, &Path, &str); 4] = [
        (
            "no manifest",
            &empty,
            "no framebind-app.properties in this folder or above",
        ),
        (
            "no settings",
            &no_settings,
            "the folder app.android.project names has no settings.gradle.kts",
        ),
        (
            "no workspace",
            &no_workspace,
            "the folder app.rust.workspace names has no Cargo.toml",
        ),
        (
            "bad module",
            &bad_module,
            "app.android.module in framebind-app.properties is not a Gradle project path",
        ),
    ];
    for (case, app, message) in cases {
        let folder = if case == "no manifest" {
            app.to_path_buf()
        } else {
            app.join("app")
        };
        let run = machine.build(&folder, &[], &[]);
        assert_eq!(run.code, Some(2), "{case}: {}", run.err);
        assert!(run.err.starts_with(message), "{case}: {}", run.err);
        run.assert_no_build(case);
    }
    let run = machine.build(&good.join("app"), &["--abi", "mips"], &[]);
    assert_eq!(run.code, Some(64), "unknown --abi: {}", run.err);
    run.assert_no_build("unknown --abi");
    let no_sdk = Command::new(env!("CARGO_BIN_EXE_framebind"))
        .arg("build")
        .current_dir(good.join("app"))
        .env("PATH", &machine.bin)
        .env("STUB_LOG", &machine.log)
        .env_remove("ANDROID_HOME")
        .output()
        .expect("the framebind binary runs");
    assert_eq!(no_sdk.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&no_sdk.stderr).starts_with("no Android SDK"));
    fs::remove_file(machine.sdk.join("build-tools/36.0.0/zipalign")).expect("removed");
    let run = machine.build(&good.join("app"), &[], &[]);
    assert_eq!(run.code, Some(2), "no zipalign: {}", run.err);
    assert!(
        run.err.starts_with("the SDK has no zipalign"),
        "{}",
        run.err
    );
    run.assert_no_build("no zipalign");
}

#[test]
fn a_misaligned_apk_prints_its_bad_lines() {
    let machine = BuildMachine::new("build-bad");
    let good = machine.app("good", "");
    let apk = good.join("android/app/build/outputs/apk/debug/app-debug.apk");
    make_apk(&apk);
    let run = machine.build(
        &good.join("app"),
        &["debug"],
        &[
            ("ZIPALIGN_EXIT", "1"),
            (
                "ZIPALIGN_OUT",
                "      4096 lib/arm64-v8a/libexample.so (BAD - 4096)",
            ),
        ],
    );
    assert_eq!(run.code, Some(1));
    assert_eq!(
        run.err,
        format!(
            "      4096 lib/arm64-v8a/libexample.so (BAD - 4096)\n{} is not aligned for 16 KB \
             pages (zipalign -c -P 16 -v 4)\n",
            apk.display()
        )
    );
    assert!(!run.out.contains("APK: "), "{}", run.out);
}

#[test]
fn gradle_or_a_missing_apk_fails_the_step() {
    let machine = BuildMachine::new("build-fail");
    let no_apk = machine.app("no-apk", "");
    let run = machine.build(&no_apk.join("app"), &[], &[]);
    assert_eq!(run.code, Some(1));
    assert_eq!(
        run.err,
        format!(
            "the build made no APK at {}\n",
            no_apk
                .join("android/app/build/outputs/apk/debug/app-debug.apk")
                .display()
        )
    );
    assert_eq!(run.log_of("zipalign"), "", "zipalign ran");
    let good = machine.app("good", "");
    make_apk(&good.join("android/app/build/outputs/apk/debug/app-debug.apk"));
    let run = machine.build(&good.join("app"), &[], &[("GRADLE_EXIT", "3")]);
    assert_eq!(run.code, Some(1), "Gradle's own code is not passed on");
    assert_eq!(run.err, "the Gradle build failed; its error is above\n");
    assert_eq!(run.out, "");
}

#[test]
fn build_shapes_its_gradle_line_end_to_end() {
    let machine = BuildMachine::new("build-shapes");
    let good = machine.app("good", "");
    make_apk(&good.join("android/app/build/outputs/apk/debug/app-debug.apk"));
    let root = good.join("android");
    let run = machine.build(
        &good.join("app"),
        &["debug", "--abi", "all", "--", "--offline", "--stacktrace"],
        &[],
    );
    assert_eq!(run.code, Some(0), "{}", run.err);
    assert_eq!(
        run.log_of("gradle"),
        format!(
            "{} | -Pframebind.abis=arm64-v8a,x86_64 --offline --stacktrace assembleDebug\n",
            root.display()
        )
    );
    let run = machine.build(
        &good.join("app"),
        &["--abi", "device"],
        &[
            ("ADB_DEVICES", "old\\toffline\\nR5CT\\tdevice\\n\\n"),
            ("ADB_ABI", "x86_64"),
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.err);
    assert!(
        run.log_of("adb")
            .ends_with("| -s R5CT shell getprop ro.product.cpu.abi\n")
    );
    assert!(
        run.log_of("gradle")
            .ends_with("-Pframebind.abis=x86_64 assembleDebug\n")
    );
    let run = machine.build(
        &good.join("app"),
        &["--abi", "device"],
        &[("ADB_DEVICES", "a\\tdevice\\nb\\tdevice\\n")],
    );
    assert_eq!(run.code, Some(2), "{}", run.err);
    run.assert_no_build("two devices");
}

#[test]
fn a_nested_module_and_no_lock_end_to_end() {
    let machine = BuildMachine::new("build-nested");
    let nested = machine.app("nested", "app.android.module = :apps:shell\n");
    fs::remove_file(nested.join("Cargo.lock")).expect("removed");
    let apk = nested.join("android/apps/shell/build/outputs/apk/debug/shell-debug.apk");
    make_apk(&apk);
    let run = machine.build(&nested.join("app"), &[], &[]);
    assert_eq!(run.code, Some(0), "{}", run.err);
    assert_eq!(run.out, format!("APK: {}\n", apk.display()));
    assert!(
        run.log_of("cargo")
            .starts_with(&format!("{} | generate-lockfile\n", nested.display())),
        "{}",
        run.log_of("cargo")
    );
}
