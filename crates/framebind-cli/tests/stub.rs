//! The real binary end to end on shell stubs of the tools, on a `PATH` the test controls, as
//! `scripts/build-android-test.sh` does. Unix only: on Windows a stub must be a `.exe`.
#![cfg(unix)]

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

mod support;
mod version;

use support::TempFolder;
use version::pin;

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

/// The Apple targets the stub `rustup` lists, as `echo` lines: a Mac's rows check them.
const APPLE_TARGET_ECHOES: &str =
    r#"echo "aarch64-apple-ios"; echo "aarch64-apple-ios-sim"; echo "aarch64-apple-darwin""#;

/// The name and the hash the stub `security` prints for one identity: the report must hold
/// neither.
const IDENTITY_NAME: &str = "Apple Development: Jane Doe (TEAM123456)";
const IDENTITY_HASH: &str = "0A1B2C3D4E5F60718293A4B5C6D7E8F901234567";

/// Stubs of the Mac's own tools in `bin`, answering as a healthy Mac does: a selected Xcode
/// folder that exists, Xcode 26.1, every tool and SDK, one identity, one simulator runtime.
/// Off a Mac the Apple rows are not applicable and none of them runs.
fn apple_stubs(root: &Path, bin: &Path) {
    let developer = root.join("Xcode.app/Contents/Developer");
    fs::create_dir_all(&developer).expect("the developer folder is created");
    stub(
        &bin.join("xcode-select"),
        &format!(r#"echo "{}""#, developer.display()),
    );
    stub(
        &bin.join("xcodebuild"),
        r#"echo "Xcode 26.1"; echo "Build version 17B55""#,
    );
    stub(
        &bin.join("xcrun"),
        r#"case "$1" in
--find) echo "/stub/$2" ;;
--sdk) echo "/stub/$2.sdk" ;;
simctl) echo "== Runtimes =="; echo "iOS 26.1 (26.1 - 23B80) - com.apple.CoreSimulator.SimRuntime.iOS-26-1" ;;
*) exit 1 ;;
esac"#,
    );
    stub(
        &bin.join("security"),
        &format!(
            r#"echo "  1) {IDENTITY_HASH} \"{IDENTITY_NAME}\""; echo "     1 valid identities found""#
        ),
    );
}

/// A machine of stubs: rustup, cargo, cargo-ndk, java and adb in `bin`, the Mac's tools, and an
/// SDK with every package but the NDK.
fn stub_machine(root: &Path) -> (PathBuf, PathBuf) {
    let bin = root.join("bin");
    let sdk = root.join("sdk");
    stub(
        &bin.join("rustup"),
        &r#"case "$1" in
--version) echo "rustup 1.29.3 (stub)" ;;
toolchain) echo "1.101.0-aarch64-apple-darwin (default)" ;;
target) echo "aarch64-linux-android"; echo "x86_64-linux-android"; APPLE_ECHOES ;;
*) exit 1 ;;
esac"#
            .replace("APPLE_ECHOES", APPLE_TARGET_ECHOES),
    );
    apple_stubs(root, &bin);
    // What the Linux rows ask: the C compiler, the toolchain's host and the fonts.
    stub(&bin.join("cc"), "exit 1");
    stub(
        &bin.join("rustc"),
        r#"echo "rustc 1.101.0 (stub)"; echo "host: x86_64-unknown-linux-gnu""#,
    );
    stub(&bin.join("fc-list"), r#"echo "/f/a.ttf: A""#);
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
    doctor_command(root, folder, bin, sdk, extra)
        .output()
        .expect("the framebind binary runs")
}

/// The run of [`doctor_in`], not started.
fn doctor_command(root: &Path, folder: &Path, bin: &Path, sdk: &Path, extra: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_framebind"));
    command
        .args(["doctor", "--offline"])
        .args(extra)
        .current_dir(folder)
        .env("PATH", bin)
        .env("HOME", root)
        .env("ANDROID_HOME", sdk)
        .env_remove("JAVA_HOME")
        .env_remove("DEVELOPER_DIR")
        .env_remove("ANDROID_SERIAL");
    command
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
fn doctor_prints_the_apple_rows_end_to_end() {
    let folder = TempFolder::new("doctor-apple");
    let (bin, sdk) = stub_machine(&folder.path);
    let output = doctor(&folder.path, &bin, &sdk);
    let report = String::from_utf8(output.stdout).expect("the report is UTF-8");
    let rows = [
        "Xcode",
        "Xcode version",
        "Command-line tools",
        "Apple SDKs",
        "Apple targets",
        "signing identities",
        "simulator runtimes",
    ];
    if cfg!(target_os = "macos") {
        for line in [
            "ok   Xcode: selected with xcode-select\n",
            "ok   Xcode version: 26.1\n",
            "ok   Command-line tools: swiftc, actool, codesign and lipo\n",
            "ok   Apple SDKs: iphoneos, iphonesimulator and macosx\n",
            "ok   Apple targets: aarch64-apple-ios, aarch64-apple-ios-sim and aarch64-apple-darwin\n",
            "ok   signing identities: Apple Development: 1, Apple Distribution: 0, Developer ID \
             Application: 0, other: 0\n",
            "ok   simulator runtimes: 1 iOS runtime\n",
        ] {
            assert!(report.contains(line), "{line}in {report}");
        }
    } else {
        for row in rows {
            let line = format!("n/a  {row}: not applicable on this OS\n");
            assert!(report.contains(&line), "{line}in {report}");
        }
    }
    // Neither the identity's name nor its hash, nor the stub folder, reaches the report.
    for secret in [IDENTITY_NAME, IDENTITY_HASH, "Jane", "TEAM123456"] {
        assert!(!report.contains(secret), "{secret} in {report}");
    }
    assert!(
        !report.contains(&*folder.path.to_string_lossy()),
        "{report}"
    );
}

/// The libraries and the drivers are the machine's own, so their rows are checked by name alone.
#[test]
fn doctor_prints_the_linux_rows_end_to_end() {
    let folder = TempFolder::new("doctor-linux");
    let (bin, sdk) = stub_machine(&folder.path);
    let output = doctor_command(&folder.path, &folder.path, &bin, &sdk, &[])
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("LD_LIBRARY_PATH")
        .env("DISPLAY", ":0")
        .env("XDG_CURRENT_DESKTOP", "secret-desktop")
        .env("VK_LAYER_PATH", "/secret/layers")
        .output()
        .expect("the framebind binary runs");
    let report = String::from_utf8(output.stdout).expect("the report is UTF-8");
    let rows = [
        "C library",
        "C linker",
        "Wayland session",
        "compositor",
        "runtime libraries",
        "Vulkan driver",
        "fonts",
        "loader variables",
    ];
    for row in rows {
        let elsewhere = format!("n/a  {row}: not applicable on this OS\n");
        assert!(report.contains(&format!(" {row}: ")), "{row} in {report}");
        assert_eq!(
            report.contains(&elsewhere),
            !cfg!(target_os = "linux"),
            "{row} in {report}"
        );
    }
    if cfg!(target_os = "linux") {
        for line in [
            "ok   C library: glibc, x86_64\n",
            "ok   C linker: cc found\n",
            "warn Wayland session: this is an X11 session,",
            "ok   compositor: other\n",
            "ok   fonts: 1 font\n",
            "warn loader variables: VK_LAYER_PATH is set:",
        ] {
            assert!(report.contains(line), "{line}in {report}");
        }
    }
    assert!(!report.contains("secret"), "{report}");
}

/// The stubs are Unix programs, so the Windows rows are never the machine's own here.
#[test]
fn doctor_prints_the_windows_rows_end_to_end() {
    let folder = TempFolder::new("doctor-windows");
    let (bin, sdk) = stub_machine(&folder.path);
    let output = doctor(&folder.path, &bin, &sdk);
    let report = String::from_utf8(output.stdout).expect("the report is UTF-8");
    for row in [
        "Windows version",
        "MSVC target",
        "C++ build tools",
        "Windows SDK",
        "Direct3D 11",
        "Vulkan runtime",
        "Vulkan drivers",
        "Vulkan variables",
        "long paths",
        "archive tool",
    ] {
        let line = format!("n/a  {row}: not applicable on this OS\n");
        assert!(report.contains(&line), "{line}in {report}");
    }
}

#[test]
fn a_failing_security_with_v_leaks_no_identity_end_to_end() {
    let folder = TempFolder::new("doctor-apple-v");
    let (bin, sdk) = stub_machine(&folder.path);
    // The identity is on standard output and on standard error of a failing `security`.
    stub(
        &bin.join("security"),
        &format!(
            r#"echo "  1) {IDENTITY_HASH} \"{IDENTITY_NAME}\""; echo "{IDENTITY_NAME} {IDENTITY_HASH}" >&2; exit 44"#
        ),
    );
    let output = doctor_in(&folder.path, &folder.path, &bin, &sdk, &["-v"]);
    let report = String::from_utf8(output.stdout).expect("the report is UTF-8");
    let error = String::from_utf8(output.stderr).expect("the error is UTF-8");
    if cfg!(target_os = "macos") {
        assert!(
            report
                .contains("warn signing identities: not checked: security find-identity failed\n"),
            "{report}"
        );
        // `-v` prints the command line, which holds no identity.
        assert!(
            error.contains("security find-identity -v -p codesigning\n"),
            "{error}"
        );
    }
    for secret in [IDENTITY_NAME, IDENTITY_HASH, "Jane", "TEAM123456"] {
        assert!(!report.contains(secret), "{secret} in {report}");
        assert!(!error.contains(secret), "{secret} in {error}");
    }
}

// --- doctor --fix ------------------------------------------------------------------------------
// The stubs log their arguments in `STUB_LOG`; a fix leaves a file there, so the stub's answer
// to the checks run again changes.

/// Runs `framebind doctor --offline --fix` in `root`, with `HOME` at `root` and `STUB_LOG` at
/// `log`, writing `input` to its standard input from another thread: a reader that stops reading
/// closes the pipe, and the write then ends with an error, which is dropped.
fn fix_with_input(root: &Path, bin: &Path, sdk: &Path, log: &Path, input: Vec<u8>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_framebind"))
        .args(["doctor", "--offline", "--fix"])
        .current_dir(root)
        .env("PATH", bin)
        .env("HOME", root)
        .env("ANDROID_HOME", sdk)
        .env("STUB_LOG", log)
        .env_remove("JAVA_HOME")
        .env_remove("DEVELOPER_DIR")
        .env_remove("ANDROID_SERIAL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the framebind binary runs");
    let mut stdin = child.stdin.take().expect("standard input is piped");
    let writer = std::thread::spawn(move || drop(stdin.write_all(&input)));
    let output = child.wait_with_output().expect("the run ends");
    writer.join().expect("the writer ends");
    output
}

/// A stub machine for `--fix` and its log folder.
fn fix_machine(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let (bin, sdk) = stub_machine(root);
    let log = root.join("log");
    fs::create_dir_all(&log).expect("the log folder is created");
    (bin, sdk, log)
}

#[test]
fn fix_installs_a_missing_target_end_to_end() {
    let folder = TempFolder::new("fix-target");
    let (bin, sdk, log) = fix_machine(&folder.path);
    let ndk = pin("ndk");
    write(
        &sdk.join("ndk").join(&ndk).join("source.properties"),
        &format!("Pkg.Revision = {ndk}\n"),
    );
    let rust = pin("rust");
    let targets = pin("rust-targets");
    let (first, second) = targets.split_once(' ').expect("two targets");
    stub(
        &bin.join("rustup"),
        &format!(
            r#"echo "$*" >>"$STUB_LOG/rustup"
case "$1" in
--version) echo "rustup 1.29.3 (stub)" ;;
toolchain) echo "{rust}-aarch64-apple-darwin (default)" ;;
target)
  if [ "$2" = add ]; then : >"$STUB_LOG/added"; exit 0; fi
  echo "{first}"
  {APPLE_TARGET_ECHOES}
  if [ -f "$STUB_LOG/added" ]; then echo "{second}"; fi ;;
*) exit 1 ;;
esac"#
        ),
    );
    let output = fix_with_input(&folder.path, &bin, &sdk, &log, b"y\n".to_vec());
    let report = String::from_utf8(output.stdout).expect("the report is UTF-8");
    let error = String::from_utf8(output.stderr).expect("the error is UTF-8");
    assert_eq!(output.status.code(), Some(0), "{report}{error}");
    let add = format!("target add --toolchain {rust} {second}");
    assert!(
        report.contains(&format!(
            "fail Android targets: missing: {second}\n     fix: rustup {add}\n"
        )),
        "{report}"
    );
    assert!(
        report.contains(&format!(
            "runs these commands, in order:\n  rustup {add}\nRun these commands? [y/N] "
        )),
        "{report}"
    );
    let (_, again) = report
        .split_once("The checks, run again:\n")
        .unwrap_or_else(|| panic!("no second report in {report}"));
    assert!(
        again.contains(&format!("ok   Android targets: {first} and {second}\n")),
        "{again}"
    );
    let logged = fs::read_to_string(log.join("rustup")).expect("rustup ran");
    assert_eq!(
        logged.lines().filter(|line| *line == add).count(),
        1,
        "{logged}"
    );
}

#[test]
fn fix_gives_sdkmanager_no_standard_input() {
    let folder = TempFolder::new("fix-input");
    let (bin, sdk, log) = fix_machine(&folder.path);
    let ndk = pin("ndk");
    let ndk_folder = sdk.join("ndk").join(&ndk);
    fs::create_dir_all(&ndk_folder).expect("the NDK folder is created");
    // The stub keeps every line it reads, as a licence prompt would read the answer.
    stub(
        &sdk.join("cmdline-tools/latest/bin/sdkmanager"),
        &format!(
            r#"while read -r line; do echo "$line" >>"$STUB_LOG/sdkmanager-input"; done
echo "$*" >>"$STUB_LOG/sdkmanager"
echo "Pkg.Revision = {ndk}" >"{}/source.properties""#,
            ndk_folder.display()
        ),
    );
    // Far more than the tool's own read takes from the pipe, so a fix command that shared the
    // tool's standard input would read the rest.
    let input = b"y\n".repeat(64 * 1024);
    let output = fix_with_input(&folder.path, &bin, &sdk, &log, input);
    let report = String::from_utf8(output.stdout).expect("the report is UTF-8");
    let error = String::from_utf8(output.stderr).expect("the error is UTF-8");
    assert_eq!(output.status.code(), Some(0), "{report}{error}");
    let logged = fs::read_to_string(log.join("sdkmanager")).expect("sdkmanager ran");
    assert_eq!(logged, format!("ndk;{ndk}\n"));
    assert!(
        !log.join("sdkmanager-input").exists(),
        "sdkmanager read the tool's standard input"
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
        self.command("build", folder, arguments, extra)
    }

    /// Runs `framebind <command>` as [`Self::build`] describes.
    fn command(
        &self,
        command: &str,
        folder: &Path,
        arguments: &[&str],
        extra: &[(&str, &str)],
    ) -> BuildRun {
        for name in ["cargo", "gradle", "zipalign", "adb"] {
            drop(fs::remove_file(self.log.join(name)));
        }
        let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
            .arg(command)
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

/// The bytes are those of the certificate the Android build tools make.
#[test]
fn a_debug_signed_release_is_warned_of_end_to_end() {
    let machine = BuildMachine::new("build-debug-key");
    let app = machine.app("app", "");
    for (profile, warned) in [("release", true), ("debug", false)] {
        let apk = app.join(format!(
            "android/app/build/outputs/apk/{profile}/app-{profile}.apk"
        ));
        write(&apk, "PK\x06\x03\x55\x04\x03\x0c\x0dAndroid Debug");
        let run = machine.build(&app.join("app"), &[profile, "--abi", "x86_64"], &[]);
        assert_eq!(run.code, Some(0), "{}", run.err);
        assert_eq!(run.out, format!("APK: {}\n", apk.display()));
        let warning = "warning: this release is signed with Android's debug key";
        assert_eq!(run.err.starts_with(warning), warned, "{}", run.err);
    }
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

// --- run ---------------------------------------------------------------------------------------
// `run` on the build machine, with a stub adb that answers the whole sequence: `ADB_DEVICES`,
// `ADB_ABI`, `ADB_RESOLVE` (the resolve answer, with `\n` escapes), `ADB_NO_PIDOF`,
// `ADB_INSTALL_EXIT` and `ADB_LOGCAT_EXIT` set its answers. No test touches a device.

const RUN_ID: &str = "dev.framebind.example";
const RUN_COMPONENT: &str = "dev.framebind.example/dev.framebind.example.MainActivity";
const INSTALL_NOTICE: &str = "Confirm the install on the phone if it asks.\n";
const FOLLOWING_NOTICE: &str = "Following the log of the app (tag Framebind); Ctrl-C ends it.\n";

/// A build machine whose adb answers every call `run` makes.
fn run_machine(name: &str) -> BuildMachine {
    let machine = BuildMachine::new(name);
    stub(
        &machine.sdk.join("platform-tools/adb"),
        &format!(
            r#"echo "$PWD | $*" >>"$STUB_LOG/adb"
case "$1" in
devices) echo "List of devices attached"; printf '%b' "$ADB_DEVICES" ;;
-s)
  shift 2
  case "$1" in
  install) echo "Performing Streamed Install"; echo "Success"; exit "${{ADB_INSTALL_EXIT:-0}}" ;;
  logcat) echo "I/Framebind( 4242): hello from the app"; exit "${{ADB_LOGCAT_EXIT:-0}}" ;;
  shell)
    shift
    case "$1" in
    getprop) echo "$ADB_ABI" ;;
    cmd) printf '%b' "${{ADB_RESOLVE:-priority=0 isDefault=true\n{RUN_COMPONENT}\n}}" ;;
    am) echo "Starting: Intent {{ cmp={RUN_COMPONENT} }}" ;;
    pidof)
      if [ -n "${{ADB_NO_PIDOF:-}}" ]; then echo "pidof: not found" >&2; exit 127; fi
      echo 4242 ;;
    ps) echo "  PID NAME"; echo "    1 init"; echo " 4242 {RUN_ID}" ;;
    *) exit 1 ;;
    esac ;;
  *) exit 1 ;;
  esac ;;
*) exit 1 ;;
esac"#
        ),
    );
    machine
}

fn run_app(machine: &BuildMachine) -> (PathBuf, PathBuf) {
    let app = machine.app("good", "");
    let apk = app.join("android/app/build/outputs/apk/debug/app-debug.apk");
    make_apk(&apk);
    (app, apk)
}

#[test]
fn run_installs_and_starts_end_to_end() {
    let machine = run_machine("run-whole");
    let (app, apk) = run_app(&machine);
    let run = machine.command(
        "run",
        &app.join("app"),
        &[],
        &[("ADB_DEVICES", "R5CT\\tdevice\\n"), ("ADB_ABI", "x86_64")],
    );
    assert_eq!(run.code, Some(0), "{}", run.err);
    assert_eq!(run.err, "");
    assert_eq!(
        run.out,
        format!(
            "{INSTALL_NOTICE}Performing Streamed Install\nSuccess\n{FOLLOWING_NOTICE}\
             I/Framebind( 4242): hello from the app\n"
        ),
        "the notice comes before the install, adb's output and the log are unchanged"
    );
    assert!(
        run.log_of("gradle")
            .ends_with("| -Pframebind.abis=x86_64 assembleDebug\n")
    );
    let folder = app.join("app");
    let line = |rest: &str| format!("{} | -s R5CT {rest}\n", folder.display());
    assert_eq!(
        run.log_of("adb"),
        format!(
            "{}| devices\n{}{}{}{}{}{}",
            format_args!("{} ", folder.display()),
            line("shell getprop ro.product.cpu.abi"),
            line(&format!("install -r {}", apk.display())),
            line(&format!(
                "shell cmd package resolve-activity --brief -c \
                 android.intent.category.LAUNCHER {RUN_ID}"
            )),
            line(&format!("shell am start -n {RUN_COMPONENT}")),
            line(&format!("shell pidof {RUN_ID}")),
            line("logcat --pid=4242 -s Framebind"),
        )
    );
}

#[test]
fn run_chooses_the_device_end_to_end() {
    let machine = run_machine("run-choice");
    let (app, _) = run_app(&machine);
    let two = "a1\\tdevice\\nb2\\tdevice\\n";
    let run = machine.command("run", &app.join("app"), &[], &[("ADB_DEVICES", two)]);
    assert_eq!(run.code, Some(2), "{}", run.err);
    assert_eq!(
        run.err,
        "adb lists more than one device; choose one with --device <serial> or ANDROID_SERIAL\n"
    );
    run.assert_no_build("two devices");
    assert_eq!(run.log_of("adb").lines().count(), 1, "only adb devices ran");
    let env = [
        ("ADB_DEVICES", two),
        ("ADB_ABI", "arm64-v8a"),
        ("ANDROID_SERIAL", "b2"),
    ];
    make_apk(&app.join("android/app/build/outputs/apk/debug/app-debug.apk"));
    let run = machine.command("run", &app.join("app"), &[], &env);
    assert_eq!(run.code, Some(0), "{}", run.err);
    assert!(run.log_of("adb").contains("| -s b2 install -r "));
    let run = machine.command("run", &app.join("app"), &["--device", "a1"], &env);
    assert_eq!(run.code, Some(0), "{}", run.err);
    let log = run.log_of("adb");
    assert!(log.contains("| -s a1 install -r "), "the flag wins: {log}");
    assert!(!log.contains("-s b2"), "{log}");
}

#[test]
fn run_stops_at_each_failing_step_end_to_end() {
    let machine = run_machine("run-failures");
    let (app, _) = run_app(&machine);
    let one = ("ADB_DEVICES", "R5CT\\tdevice\\n");
    let abi = ("ADB_ABI", "arm64-v8a");
    let folder = app.join("app");
    let run = machine.command("run", &folder, &[], &[one, abi, ("ADB_INSTALL_EXIT", "1")]);
    assert_eq!(run.code, Some(1));
    assert_eq!(run.err, "adb install failed; its message is above\n");
    assert!(!run.log_of("adb").contains("resolve-activity"));
    let bad = ("ADB_RESOLVE", "dev.framebind.example/.Main;reboot\\n");
    let run = machine.command("run", &folder, &[], &[one, abi, bad]);
    assert_eq!(run.code, Some(1));
    assert_eq!(
        run.err,
        "adb gave no single launcher activity in the form package/class\n"
    );
    assert!(
        !run.log_of("adb").contains("am start"),
        "nothing was started"
    );
    let run = machine.command("run", &folder, &[], &[one, abi, ("ADB_LOGCAT_EXIT", "1")]);
    assert_eq!(run.code, Some(1));
    assert_eq!(run.err, "adb logcat ended with an error\n");
    let run = machine.command(
        "run",
        &folder,
        &[],
        &[one, abi, ("ADB_DEVICES", "R5CT\\tunauthorized\\n")],
    );
    assert_eq!(run.code, Some(2));
    assert_eq!(
        run.err,
        "the attached device is not authorized: allow USB debugging on the device\n"
    );
    run.assert_no_build("unauthorized");
    let run = machine.command("run", &folder, &["--device", "a b"], &[]);
    assert_eq!(run.code, Some(64));
    assert_eq!(run.log_of("adb"), "", "no adb call for a bad serial");
}

#[test]
fn run_falls_back_to_ps_end_to_end() {
    let machine = run_machine("run-ps");
    let (app, _) = run_app(&machine);
    let run = machine.command(
        "run",
        &app.join("app"),
        &[],
        &[
            ("ADB_DEVICES", "R5CT\\tdevice\\n"),
            ("ADB_ABI", "arm64-v8a"),
            ("ADB_NO_PIDOF", "1"),
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.err);
    let log = run.log_of("adb");
    assert!(log.contains("shell pidof "), "{log}");
    assert!(log.contains("shell ps -A -o PID,NAME"), "{log}");
    assert!(log.ends_with("logcat --pid=4242 -s Framebind\n"), "{log}");
}

// --- add ---------------------------------------------------------------------------------------
// `add --plugin` on an app `framebind create --offline` wrote, with the fixture plugin package
// `tests/fixtures/star-rating` copied beside it and a stub cargo that logs `<folder> | <arguments>`.
// The fixture's manifest is stored as `Cargo.toml.in`, as the template's are, since `cargo package`
// leaves out a folder that holds a `Cargo.toml`; the copy writes it as `Cargo.toml`.

/// Copies the folder `from` into `to`, file by file, writing `Cargo.toml.in` as `Cargo.toml`.
fn copy_folder(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).expect("the fixture folder is read") {
        let entry = entry.expect("an entry");
        let name = entry.file_name();
        let target = if name == "Cargo.toml.in" {
            to.join("Cargo.toml")
        } else {
            to.join(name)
        };
        if entry.file_type().expect("a type").is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            fs::create_dir_all(to).expect("the folder is created");
            fs::copy(entry.path(), &target).expect("the file is copied");
        }
    }
}

/// Every file under `folder` with its bytes, keyed by its path inside `folder`.
fn snapshot(folder: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(&next).expect("the folder is read") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let bytes = fs::read(&path).expect("the file is read");
                let inside = path.strip_prefix(folder).expect("inside").to_path_buf();
                files.insert(inside, bytes);
            }
        }
    }
    files
}

#[test]
fn add_plugin_rewrites_every_file_end_to_end() {
    let machine = BuildMachine::new("add");
    let apps = machine.root.join("apps");
    fs::create_dir_all(&apps).expect("the apps folder is created");
    let create = machine.command("create", &apps, &["hello", "--offline"], &[]);
    assert_eq!(create.code, Some(0), "{}", create.err);
    let plugin = machine.root.join("plugins/star-rating");
    copy_folder(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/star-rating"),
        &plugin,
    );
    let app = apps.join("hello");
    let before = snapshot(&app);

    let add = machine.command("add", &app, &["--plugin", "../../plugins/star-rating"], &[]);
    assert_eq!(add.code, Some(0), "{}", add.err);
    assert!(add.out.contains("checkPermissions"), "{}", add.out);
    let after = snapshot(&app);
    let changed: Vec<&PathBuf> = after
        .iter()
        .filter(|(path, bytes)| before.get(*path) != Some(*bytes))
        .map(|(path, _)| path)
        .collect();
    let kotlin = PathBuf::from("android/app/src/main/java/com/example/hello/FramebindPlugins.kt");
    assert_eq!(
        changed,
        [
            &PathBuf::from("android/app/build.gradle.kts"),
            &kotlin,
            &PathBuf::from("android/settings.gradle.kts"),
            &PathBuf::from("framebind-app.properties"),
        ],
        "only the four files change, and no temporary file is left"
    );
    let text = |files: &std::collections::BTreeMap<PathBuf, Vec<u8>>, path: &str| {
        String::from_utf8(files[&PathBuf::from(path)].clone()).expect("UTF-8")
    };
    assert_eq!(
        text(&after, "android/settings.gradle.kts"),
        text(&before, "android/settings.gradle.kts").replace(
            "// framebind add: plugins end",
            "include(\":plugin-star-rating\")\nproject(\":plugin-star-rating\").projectDir = \
             file(\"../../../plugins/star-rating/android\")\n// framebind add: plugins end"
        )
    );
    assert_eq!(
        text(&after, "android/app/build.gradle.kts"),
        text(&before, "android/app/build.gradle.kts").replace(
            "    // framebind add: plugins end",
            "    implementation(project(\":plugin-star-rating\"))\n    \
             // framebind add: plugins end"
        )
    );
    assert_eq!(
        text(&after, "framebind-app.properties"),
        format!(
            "{}plugin.star-rating.module = :plugin-star-rating\n\
             plugin.star-rating.class = org.example.starrating.StarRatingPlugin\n",
            text(&before, "framebind-app.properties")
        )
    );
    assert!(
        text(&after, kotlin.to_str().expect("UTF-8"))
            .ends_with("listOf(\n    org.example.starrating.StarRatingPlugin(),\n)\n")
    );
    let views = app.join("crates/hello");
    let rust = plugin.join("rust");
    assert!(
        add.log_of("cargo").ends_with(&format!(
            "{} | add --path {}\n",
            views.display(),
            rust.display()
        )),
        "{}",
        add.log_of("cargo")
    );

    let again = machine.command("add", &app, &["--plugin", "../../plugins/star-rating"], &[]);
    assert_eq!(again.code, Some(2), "{}", again.err);
    assert_eq!(snapshot(&app), after, "a second add changes nothing");
    assert_eq!(again.log_of("cargo"), "", "a second add runs no tool");
}

#[test]
fn add_refuses_a_linked_half_end_to_end() {
    let machine = BuildMachine::new("add-link");
    let apps = machine.root.join("apps");
    fs::create_dir_all(&apps).expect("the apps folder is created");
    let create = machine.command("create", &apps, &["hello", "--offline"], &[]);
    assert_eq!(create.code, Some(0), "{}", create.err);
    let plugin = machine.root.join("plugins/star-rating");
    copy_folder(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/star-rating"),
        &plugin,
    );
    let outside = machine.root.join("outside/android");
    fs::create_dir_all(outside.parent().expect("a parent")).expect("the folder is created");
    fs::rename(plugin.join("android"), &outside).expect("the half is moved out");
    std::os::unix::fs::symlink(&outside, plugin.join("android")).expect("a link");
    let app = apps.join("hello");
    let before = snapshot(&app);
    let add = machine.command("add", &app, &["--plugin", "../../plugins/star-rating"], &[]);
    assert_eq!(add.code, Some(2), "{}", add.err);
    assert_eq!(
        add.err,
        "plugin.android in framebind-plugin.properties names a link to a folder outside the \
         plugin's folder; framebind add takes only folders inside it\n"
    );
    assert_eq!(snapshot(&app), before, "nothing written");
    assert_eq!(add.log_of("cargo"), "", "no tool ran");
}
