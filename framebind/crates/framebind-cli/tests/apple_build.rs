//! The real binary's Apple build and `run` end to end on shell stubs of the Mac's tools, on a
//! `PATH` the test controls: what it prints on standard output and error, the exit codes, and
//! that a signing
//! identity reaches `codesign` as one argument and no output, and that what a provisioning
//! profile holds is in no output and no file left behind. Mac only: on any other system the
//! build refuses before it runs a tool, which the unit tests cover through the fake.
#![cfg(target_os = "macos")]

use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::Duration;

mod support;
mod version;

/// The tool's own rule of what may be signalled.
#[path = "../src/system/follow/process_id.rs"]
mod process_id;

use process_id::ProcessId;
use support::TempFolder;
use version::pin;

/// An identity name with a team id in it; nothing the tool prints may hold it.
const MARKER: &str = "ZZ Marker: Jane Doe (TEAMMARK42)";

/// What a decoded profile holds besides the team id: the person and a device.
const PERSON: &str = "Jane Doe";
const DEVICE: &str = "DEVICEMARK-0001";
const TEAM: &str = "TEAMMARK42";

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("the folder is created");
    fs::write(path, text).expect("the file is written");
}

fn stub(path: &Path, body: &str) {
    write(path, &format!("#!/bin/sh\n{body}\n"));
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("the stub runs");
}

/// A machine of stubs in `bin` and an app in `app`: the Mac route's tools, answering as a build
/// does. `codesign` keeps its arguments in `codesign.log` and prints the marker on standard
/// output and standard error, as the real one does with an identity, on success and on failure.
fn machine(root: &Path) -> (PathBuf, PathBuf) {
    let bin = root.join("bin");
    let app = root.join("hello");
    let archive = root.join("target/aarch64-apple-darwin/debug/libhello_apple.a");
    write(&archive, "archive");
    let sdk = root.join("sdk");
    fs::create_dir_all(&sdk).expect("the SDK folder");
    write(
        &root.join("targets.txt"),
        "aarch64-apple-darwin\naarch64-apple-ios\naarch64-apple-ios-sim\n",
    );
    stub(
        &bin.join("rustup"),
        &format!("/bin/cat \"{}\"", root.join("targets.txt").display()),
    );
    stub(
        &bin.join("cargo"),
        &format!(
            r#"echo cargo >> "{log}"
echo '{{"reason":"compiler-artifact","target":{{"name":"hello_apple","crate_types":["staticlib"]}},"filenames":["{archive}"]}}'"#,
            log = root.join("cargo.log").display(),
            archive = archive.display()
        ),
    );
    stub(
        &bin.join("xcrun"),
        &format!(
            r#"case "$1" in
--sdk) echo "{sdk}" ;;
actool) while [ $# -gt 0 ]; do if [ "$1" = --compile ]; then : > "$2/Assets.car"; fi; shift; done ;;
*) ;;
esac"#,
            sdk = sdk.display()
        ),
    );
    stub(
        &bin.join("nm"),
        r#"case "$1" in
-u) echo "_objc_msgSend"; echo "_CACurrentMediaTime" ;;
*) echo "0000000000000010 T _framebind_host_abi_version" ;;
esac"#,
    );
    stub(
        &bin.join("otool"),
        r#"echo " cmd LC_BUILD_VERSION"; echo " platform 1"; echo " minos 14.0""#,
    );
    stub(
        &bin.join("plutil"),
        r#"if [ "$1" = -extract ]; then echo hello; fi"#,
    );
    stub(&bin.join("PlistBuddy"), "exit 0");
    stub(
        &bin.join("codesign"),
        &format!(
            r#"for argument in "$@"; do echo "$argument" >> "{log}"; done
previous=""
for argument in "$@"; do
  if [ "$previous" = --entitlements ]; then
    /bin/cp "$argument" "{root}/entitlements.seen"
    /usr/bin/stat -f %Lp "$argument" > "{root}/entitlements.mode"
  fi
  previous="$argument"
done
echo "{MARKER}: stub codesign was here"
echo "{MARKER}: stub codesign was here" >&2"#,
            log = root.join("codesign.log").display(),
            root = root.display()
        ),
    );
    write(
        &app.join("framebind-apple.properties"),
        "apple.platforms = mac\napple.id = com.example.hello\napple.name = Hello\n\
         apple.crate = hello-apple\n",
    );
    write(
        &app.join("apple/FramebindHost/VERSION"),
        &format!("{}\n", pin("framebind")),
    );
    write(
        &app.join("apple/FramebindHost/Sources/FramebindHostFFI/include/framebind_host.h"),
        "uint32_t framebind_host_abi_version(void);\n",
    );
    write(
        &app.join("apple/FramebindHost/Sources/FramebindHost/Common/A.swift"),
        "// a\n",
    );
    write(
        &app.join("apple/FramebindHost/Sources/FramebindHost/macOS/B.swift"),
        "// b\n",
    );
    write(&app.join("apple/App/macOS/AppDelegate.swift"), "// c\n");
    write(&app.join("apple/App/macOS/Info.plist"), "<plist/>\n");
    write(&app.join("apple/App/Assets.xcassets/Contents.json"), "{}\n");
    (bin, app)
}

/// The same machine for an iPhone build: the app has an iOS part, and the tools answer for its
/// checks. `security` and `plutil` print what a profile holds (the person, a device, the team id)
/// the way the real tools do, on both streams where they may; `plutil` notes the mode of the
/// decoded file it is given.
fn ios_machine(root: &Path) -> (PathBuf, PathBuf) {
    let (bin, app) = machine(root);
    let archive = root.join("target/aarch64-apple-ios/debug/libhello_apple.a");
    write(&archive, "archive");
    stub(
        &bin.join("cargo"),
        &format!(
            r#"echo cargo >> "{log}"
echo '{{"reason":"compiler-artifact","target":{{"name":"hello_apple","crate_types":["staticlib"]}},"filenames":["{archive}"]}}'"#,
            log = root.join("cargo.log").display(),
            archive = archive.display()
        ),
    );
    stub(
        &bin.join("nm"),
        r#"case "$1" in
-u) echo "_objc_msgSend"; echo "_CACurrentMediaTime" ;;
*) echo "0000000000000010 T _framebind_host_abi_version" ;;
esac"#,
    );
    stub(
        &bin.join("strings"),
        r#"echo processInfo; echo systemUptime"#,
    );
    stub(
        &bin.join("otool"),
        r#"echo " cmd LC_BUILD_VERSION"; echo " platform 2"; echo " minos 16.0""#,
    );
    stub(&bin.join("zip"), r#"echo zip > "$3""#);
    stub(
        &bin.join("security"),
        &format!(
            r#"echo "{root}/security.ran" >> "{root}/security.log"
echo "<plist><dict><key>TeamName</key><string>{PERSON}</string><key>ProvisionedDevices</key><array><string>{DEVICE}</string></array></dict></plist>"
echo "{TEAM} {PERSON}" >&2"#,
            root = root.display()
        ),
    );
    stub(
        &bin.join("plutil"),
        &format!(
            r#"if [ "$1" != -extract ]; then exit 0; fi
case "$2" in
CFBundleExecutable) echo hello ;;
NSPrivacyAccessedAPITypes.0) echo "<plist/>" ;;
NSPrivacyAccessedAPITypes.0.NSPrivacyAccessedAPIType) echo NSPrivacyAccessedAPICategorySystemBootTime ;;
NSPrivacyAccessedAPITypes.0.NSPrivacyAccessedAPITypeReasons.0) echo 35F9.1 ;;
NSPrivacyAccessedAPITypes.*) exit 1 ;;
Entitlements)
  /usr/bin/stat -f %Lp "$6" > "{root}/decoded.mode"
  echo "<plist><dict><key>application-identifier</key><string>{TEAM}.com.example.hello</string><key>com.apple.developer.team-identifier</key><string>{TEAM}</string><key>get-task-allow</key><true/></dict></plist>" ;;
Entitlements.application-identifier) echo "{TEAM}.com.example.hello" ;;
*) exit 1 ;;
esac"#,
            root = root.display()
        ),
    );
    write(
        &app.join("framebind-apple.properties"),
        "apple.platforms = ios,mac\napple.id = com.example.hello\napple.name = Hello\n\
         apple.crate = hello-apple\n",
    );
    write(
        &app.join("apple/FramebindHost/Sources/FramebindHost/iOS/C.swift"),
        "// c\n",
    );
    write(&app.join("apple/App/iOS/AppDelegate.swift"), "// d\n");
    write(&app.join("apple/App/iOS/Info.plist"), "<plist/>\n");
    write(&app.join("apple/App/PrivacyInfo.xcprivacy"), "<plist/>\n");
    let profile = root.join("dev.mobileprovision");
    write(&profile, "PROFILE-BYTES");
    (bin, app)
}

/// Every file under `folder`, with its text; the names too are part of what must not leak.
fn files_under(folder: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(&next).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let text = fs::read(&path)
                    .map(|bytes| text(&bytes))
                    .unwrap_or_default();
                found.push((path, text));
            }
        }
    }
    found
}

/// The marker, the person, the team id and a device are in no stream and no file or file name
/// under `target/` of the app.
fn assert_nothing_leaked(app: &Path, output: &Output) {
    for stream in [text(&output.stdout), text(&output.stderr)] {
        for marker in [MARKER, PERSON, TEAM, DEVICE] {
            assert!(!stream.contains(marker), "{marker} in {stream}");
        }
    }
    for (path, contents) in files_under(&app.join("target")) {
        for marker in [MARKER, PERSON, TEAM, DEVICE] {
            assert!(
                !contents.contains(marker) && !path.to_string_lossy().contains(marker),
                "{marker} in {}",
                path.display()
            );
        }
        let name = path
            .file_name()
            .expect("a name")
            .to_string_lossy()
            .into_owned();
        assert!(
            name != ".profile.plist" && name != ".entitlements.plist",
            "{}",
            path.display()
        );
    }
}

fn framebind(bin: &Path, app: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_framebind"))
        .args(arguments)
        .current_dir(app)
        .env_clear()
        .env("PATH", bin)
        .env("HOME", app)
        .output()
        .expect("the framebind binary runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn a_mac_build_prints_steps_and_path() {
    let folder = TempFolder::new("apple-build");
    let (bin, app) = machine(&folder.path);
    let output = framebind(&bin, &app, &["build", "mac"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    // The tool reports the folder the system says it runs in, a link resolved (`/private/var`).
    let app_path = app
        .canonicalize()
        .expect("the app folder")
        .join("target/apple/mac/hello.app");
    assert_eq!(
        text(&output.stdout),
        format!(
            "ok sdk\nok cargo\nok nm\nok swiftc\nok icon\nok plist\nok codesign\nok otool\nAPP: {}\n",
            app_path.display()
        )
    );
    assert_eq!(text(&output.stderr), "");
}

/// `swiftc`'s stand-in writes the app's folder into the program, as a compiler with no neutral names
/// does.
#[test]
fn a_release_that_holds_the_apps_folder_is_refused() {
    let folder = TempFolder::new("apple-paths");
    let (bin, app) = machine(&folder.path);
    let output = framebind(&bin, &app, &["build", "mac", "release"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(text(&output.stdout).contains("ok plist\nok paths\nok codesign\n"));
    fs::remove_file(folder.path.join("codesign.log")).expect("codesign ran");
    stub(
        &bin.join("xcrun"),
        &format!(
            r#"case "$1" in
--sdk) echo "{sdk}" ;;
actool) while [ $# -gt 0 ]; do if [ "$1" = --compile ]; then : > "$2/Assets.car"; fi; shift; done ;;
swiftc) while [ $# -gt 0 ]; do if [ "$1" = -o ]; then echo "$PWD/a.swift" > "$2"; fi; shift; done ;;
esac"#,
            sdk = folder.path.join("sdk").display()
        ),
    );
    let output = framebind(&bin, &app, &["build", "mac", "release"]);
    assert_eq!(output.status.code(), Some(1));
    let error = text(&output.stderr);
    assert!(
        error.starts_with("Contents/MacOS/hello in the release holds a path of this machine"),
        "{error}"
    );
    assert!(!error.contains(&*app.to_string_lossy()), "{error}");
    assert!(!folder.path.join("codesign.log").exists());
}

#[test]
fn an_identity_reaches_codesign_alone() {
    let folder = TempFolder::new("apple-sign");
    let (bin, app) = machine(&folder.path);
    let sign = format!("--sign={MARKER}");
    let output = framebind(&bin, &app, &["-v", "build", "mac", &sign]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_nothing_leaked(&app, &output);
    assert!(text(&output.stderr).contains("codesign --force --sign <identity> --options runtime"));
    let log = fs::read_to_string(folder.path.join("codesign.log")).expect("codesign ran");
    assert!(log.lines().any(|line| line == MARKER), "{log}");
    assert!(log.lines().any(|line| line == "--verify"), "{log}");
}

#[test]
fn another_shell_version_exits_two() {
    let folder = TempFolder::new("apple-stamp");
    let (bin, app) = machine(&folder.path);
    write(&app.join("apple/FramebindHost/VERSION"), "0.0.9\n");
    let output = framebind(&bin, &app, &["build", "mac"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(text(&output.stderr).contains("the shell in apple/FramebindHost is Framebind 0.0.9"));
    assert!(!folder.path.join("codesign.log").exists());
    assert!(!app.join("target/apple").exists());
}

#[test]
fn bad_signing_options_exit_64() {
    let folder = TempFolder::new("apple-arguments");
    let (bin, app) = machine(&folder.path);
    let sign = format!("--sign={MARKER}");
    for arguments in [
        vec!["build", "ios", sign.as_str()],
        vec!["build", "ios-sim", sign.as_str()],
        vec!["build", sign.as_str()],
        vec!["build", "mac", "--profile=p", sign.as_str()],
        vec!["build", "mac", "--abi", "all"],
    ] {
        let output = framebind(&bin, &app, &arguments);
        assert_eq!(output.status.code(), Some(64), "{arguments:?}");
        assert!(
            !text(&output.stderr).contains("TEAMMARK42"),
            "{arguments:?}"
        );
    }
    assert!(!folder.path.join("codesign.log").exists());
}

#[test]
fn a_failing_codesign_exits_one() {
    let folder = TempFolder::new("apple-failing");
    let (bin, app) = machine(&folder.path);
    stub(
        &bin.join("codesign"),
        &format!("echo \"{MARKER}: failed\"\necho \"{MARKER}: failed\" >&2\nexit 1"),
    );
    let output = framebind(&bin, &app, &["build", "mac"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stderr),
        "codesign failed; its output is in target/apple/mac/codesign.log\n"
    );
    assert!(app.join("target/apple/mac/codesign.log").is_file());
    let sign = format!("--sign={MARKER}");
    let output = framebind(&bin, &app, &["-v", "build", "mac", &sign]);
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).ends_with(
        "codesign failed; its output is not kept, because it names the identity; framebind \
         doctor counts your signing identities, and --sign=- signs ad hoc\n"
    ));
    assert!(!app.join("target/apple/mac/codesign.log").exists());
    assert_nothing_leaked(&app, &output);
}

#[test]
fn a_failing_check_of_a_named_signature_keeps_no_name() {
    let folder = TempFolder::new("apple-verify");
    let (bin, app) = machine(&folder.path);
    stub(
        &bin.join("codesign"),
        &format!(
            "echo \"{MARKER}\"\necho \"{MARKER}\" >&2\nif [ \"$1\" = --verify ]; then exit 1; fi"
        ),
    );
    let sign = format!("--sign={MARKER}");
    let output = framebind(&bin, &app, &["-v", "build", "mac", &sign]);
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("codesign --verify refused the signature"));
    assert_nothing_leaked(&app, &output);
}

#[test]
fn an_ad_hoc_signature_that_does_not_verify_keeps_its_log() {
    let folder = TempFolder::new("apple-verify-adhoc");
    let (bin, app) = machine(&folder.path);
    stub(
        &bin.join("codesign"),
        "echo broken >&2\nif [ \"$1\" = --verify ]; then exit 1; fi",
    );
    let output = framebind(&bin, &app, &["build", "mac"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stderr),
        "codesign failed; its output is in target/apple/mac/codesign-verify.log\n"
    );
    assert!(app.join("target/apple/mac/codesign-verify.log").is_file());
}

#[test]
fn a_missing_rust_target_exits_two_before_cargo_runs() {
    let folder = TempFolder::new("apple-target");
    let (bin, app) = ios_machine(&folder.path);
    for (platform, installed) in [
        ("ios", "aarch64-apple-darwin\n"),
        ("mac", "aarch64-apple-ios\n"),
    ] {
        write(&folder.path.join("targets.txt"), installed);
        let output = framebind(&bin, &app, &["build", platform]);
        assert_eq!(output.status.code(), Some(2), "{platform}");
        let shown = text(&output.stderr);
        assert!(shown.contains("framebind doctor --fix"), "{shown}");
    }
    assert!(!folder.path.join("cargo.log").exists());
}

#[test]
fn an_iphone_build_with_a_profile_signs_with_private_entitlements() {
    let folder = TempFolder::new("apple-profile");
    let (bin, app) = ios_machine(&folder.path);
    let profile = folder.path.join("dev.mobileprovision");
    let sign = format!("--sign={MARKER}");
    let given = format!("--profile={}", profile.display());
    let output = framebind(&bin, &app, &["-v", "build", "ios", &sign, &given]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_nothing_leaked(&app, &output);
    assert!(text(&output.stderr).contains("codesign --force --sign <identity> --entitlements "));
    // codesign was given the entitlements file, which held them, for its owner alone, and which
    // is gone; the decoded profile was private too.
    let log = fs::read_to_string(folder.path.join("codesign.log")).expect("codesign ran");
    let lines: Vec<&str> = log.lines().collect();
    let at = lines
        .iter()
        .position(|line| *line == "--entitlements")
        .expect("--entitlements");
    assert!(!Path::new(lines[at + 1]).exists(), "{}", lines[at + 1]);
    let seen = fs::read_to_string(folder.path.join("entitlements.seen")).expect("the file");
    assert!(seen.contains("com.example.hello</string>") && seen.contains("get-task-allow"));
    for note in ["entitlements.mode", "decoded.mode"] {
        let mode = fs::read_to_string(folder.path.join(note)).expect("a mode");
        assert_eq!(mode.trim(), "600", "{note}");
    }
    // The profile went into the bundle as it is. `security` ran twice, only to decode it: to
    // check the profile before the build and again at signing.
    let embedded = app.join("target/apple/ios/Payload/hello.app/embedded.mobileprovision");
    assert_eq!(
        fs::read_to_string(embedded).expect("copied"),
        "PROFILE-BYTES"
    );
    let security = fs::read_to_string(folder.path.join("security.log")).expect("security ran");
    assert_eq!(security.lines().count(), 2, "{security}");
}

#[test]
fn a_failing_step_with_a_profile_leaves_no_temporary_file() {
    let profile_folder = TempFolder::new("apple-profile-fail");
    let (bin, app) = ios_machine(&profile_folder.path);
    let profile = profile_folder.path.join("dev.mobileprovision");
    let sign = format!("--sign={MARKER}");
    let given = format!("--profile={}", profile.display());
    // `codesign` fails, printing the marker on both streams.
    stub(
        &bin.join("codesign"),
        &format!("echo \"{MARKER}\"\necho \"{MARKER}\" >&2\nexit 1"),
    );
    let output = framebind(&bin, &app, &["-v", "build", "ios", &sign, &given]);
    assert_eq!(output.status.code(), Some(1));
    assert_nothing_leaked(&app, &output);
    // `security` fails: exit 2 with the fixed sentence.
    let second = TempFolder::new("apple-profile-fail-security");
    let (bin, app) = ios_machine(&second.path);
    let given = format!(
        "--profile={}",
        second.path.join("dev.mobileprovision").display()
    );
    stub(
        &bin.join("security"),
        &format!("echo \"{TEAM} {PERSON} {DEVICE}\"\necho \"{TEAM} {MARKER}\" >&2\nexit 1"),
    );
    let output = framebind(&bin, &app, &["-v", "build", "ios", &sign, &given]);
    assert_eq!(output.status.code(), Some(2));
    assert!(text(&output.stderr).contains("security cannot decode the file --profile names"));
    assert_nothing_leaked(&app, &output);
}

// ---- run ----

/// The most a test waits for an event of the stubs; a run that needs it has failed.
const HANG_GUARD: Duration = Duration::from_secs(60);

const SIGINT: i32 = 2;

/// The app stub, which `swiftc` stands in for: it tells the test it started, waits, and on
/// SIGTERM tells the test it was stopped. With an exit code it ends at once with it instead.
fn app_stub(root: &Path, exit_code: Option<i32>) -> String {
    let events = root.join("events");
    // An app that ends by itself first reads its standard input, which is the end of file when
    // the tool gave it none, and blocks when the tool's own pipe reached it.
    let ending = exit_code.map_or_else(
        || "wait $sleeper".to_owned(),
        |code| {
            format!(
                "IFS= read -r ignored\necho app-ended > \"{}\"\nexit {code}",
                events.display()
            )
        },
    );
    format!(
        r#"#!/bin/sh
echo $$ > "{root}/app.pid"
/bin/sleep 600 &
sleeper=$!
echo $sleeper > "{root}/app.sleeper"
trap 'kill $sleeper; echo app-stopped > "{events}"; exit 0' TERM
echo app-started > "{events}"
{ending}
"#,
        root = root.display(),
        events = events.display(),
    )
}

/// The `log` stub: it prints one line, tells the test it started, waits, and on SIGTERM tells the
/// test it was stopped. With an exit code it ends at once with it.
fn log_stub(root: &Path, exit_code: Option<i32>) -> String {
    let events = root.join("events");
    let ending = exit_code.map_or_else(
        || "wait $sleeper".to_owned(),
        |code| format!("echo log-ended > \"{}\"\nexit {code}", events.display()),
    );
    format!(
        r#"echo "stub log line, arguments: $*"
echo $$ > "{root}/log.pid"
/bin/sleep 600 &
sleeper=$!
echo $sleeper > "{root}/log.sleeper"
trap 'kill $sleeper; echo log-stopped > "{events}"; exit 0' TERM
echo log-started > "{events}"
{ending}
"#,
        root = root.display(),
        events = events.display(),
    )
}

/// The Mac machine with a `swiftc` that writes the app stub, a `log` stub and the `events` pipe
/// the stubs report to. Off the pipe's reader the stubs block, so a test opens it first.
fn run_machine(root: &Path, app_exit: Option<i32>, log_exit: Option<i32>) -> (PathBuf, PathBuf) {
    let (bin, app) = machine(root);
    write(&root.join("app-stub.sh"), &app_stub(root, app_exit));
    stub(&bin.join("log"), &log_stub(root, log_exit));
    let sdk = root.join("sdk");
    stub(
        &bin.join("xcrun"),
        &format!(
            r#"case "$1" in
--sdk) echo "{sdk}" ;;
actool) while [ $# -gt 0 ]; do if [ "$1" = --compile ]; then : > "$2/Assets.car"; fi; shift; done ;;
swiftc)
  previous=""
  for argument in "$@"; do
    if [ "$previous" = -o ]; then out="$argument"; fi
    previous="$argument"
  done
  /bin/cp "{stub}" "$out"
  /bin/chmod +x "$out" ;;
simctl) echo "== Devices ==" ;;
*) ;;
esac"#,
            sdk = sdk.display(),
            stub = root.join("app-stub.sh").display()
        ),
    );
    let made = Command::new("/usr/bin/mkfifo")
        .arg(root.join("events"))
        .status()
        .expect("mkfifo runs");
    assert!(made.success());
    (bin, app)
}

/// The events the stubs report, read from the pipe on a thread of its own; the test holds the
/// pipe open for writing too, so it never reads an end of file.
fn events(root: &Path) -> mpsc::Receiver<String> {
    let pipe = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join("events"))
        .expect("the events pipe opens");
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _held_open = pipe.try_clone().expect("the pipe is cloned");
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                return;
            }
        }
    });
    receiver
}

/// The next `count` events, in any order, or a failure after [`HANG_GUARD`].
fn next_events(receiver: &mpsc::Receiver<String>, count: usize) -> Vec<String> {
    let mut found: Vec<String> = (0..count)
        .map(|_| {
            receiver
                .recv_timeout(HANG_GUARD)
                .expect("the stubs reported within the hang guard")
        })
        .collect();
    found.sort();
    found
}

/// Ends what a failed test left running: the stubs and their `sleep`s, by the ids they wrote.
struct Leftovers(PathBuf);

impl Drop for Leftovers {
    fn drop(&mut self) {
        for name in ["app.pid", "app.sleeper", "log.pid", "log.sleeper"] {
            let written = fs::read_to_string(self.0.join(name)).ok();
            if let Some(id) = written.and_then(|text| ProcessId::parse(&text).ok()) {
                drop(
                    Command::new("/bin/kill")
                        .args(["-KILL", &id.process()])
                        .stderr(Stdio::null())
                        .status(),
                );
            }
        }
    }
}

/// Starts the real binary with its output in files, so its stubs' `sleep` children never hold a
/// pipe the test reads. It runs in a process group of its own (so a signal to the group reaches
/// the tool and what it started in the group, as a terminal's Ctrl-C does, and no test's group
/// but this one), through `perl`, which gives it SIGINT's default action: a test run from a
/// background shell inherits SIGINT as ignored, and the tool would then ignore it too.
fn start(bin: &Path, app: &Path, root: &Path, arguments: &[&str]) -> std::process::Child {
    let out = fs::File::create(root.join("stdout")).expect("a file");
    let err = fs::File::create(root.join("stderr")).expect("a file");
    Command::new("/usr/bin/perl")
        .args(["-e", "$SIG{INT} = 'DEFAULT'; exec @ARGV or die", "--"])
        .arg(env!("CARGO_BIN_EXE_framebind"))
        .args(arguments)
        .current_dir(app)
        .env_clear()
        .env("PATH", bin)
        .env("HOME", app)
        .stdin(Stdio::piped())
        .stdout(out)
        .stderr(err)
        .process_group(0)
        .spawn()
        .expect("the framebind binary runs")
}

/// Waits for the tool to end, within [`HANG_GUARD`], holding its standard input pipe open (and
/// unwritten) meanwhile, so a tool that passed the pipe on to the app leaves the app blocked.
fn finish(tool: &mut std::process::Child) -> std::process::ExitStatus {
    let held = tool.stdin.take();
    let id = process_id(tool);
    let status = std::thread::scope(|scope| {
        let (sender, receiver) = mpsc::channel();
        let waiting = &mut *tool;
        scope.spawn(move || drop(sender.send(waiting.wait())));
        if let Ok(status) = receiver.recv_timeout(HANG_GUARD) {
            return status.expect("the tool is waited for");
        }
        drop(
            Command::new("/bin/kill")
                .args(["-KILL", &id.process()])
                .status(),
        );
        panic!("the tool did not end within the hang guard");
    });
    drop(held);
    status
}

fn process_id(tool: &std::process::Child) -> ProcessId {
    ProcessId::new(tool.id()).expect("a child's id")
}

fn is_running(id: ProcessId) -> bool {
    Command::new("/bin/kill")
        .args(["-0", &id.process()])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Starts `run mac` on the stubs and waits until both are running.
fn started_run(root: &Path) -> (std::process::Child, mpsc::Receiver<String>) {
    let (bin, app) = run_machine(root, None, None);
    let reports = events(root);
    let tool = start(&bin, &app, root, &["run", "mac"]);
    assert_eq!(
        next_events(&reports, 2),
        ["app-started", "log-started"],
        "both tools started"
    );
    (tool, reports)
}

/// Sends `signal` to `target`, which [`ProcessId`] wrote.
fn send(signal: &str, target: &str) {
    let sent = Command::new("/bin/kill")
        .args([signal, "--", target])
        .status()
        .expect("kill runs");
    assert!(sent.success());
}

#[test]
fn a_sigint_to_the_tool_alone_stops_both() {
    let folder = TempFolder::new("apple-run-signal");
    let _leftovers = Leftovers(folder.path.clone());
    let (mut tool, reports) = started_run(&folder.path);
    // The signal goes to the tool's process only, as an editor's stop button sends it.
    send("-INT", &process_id(&tool).process());
    assert_eq!(finish(&mut tool).signal(), Some(SIGINT));
    assert_eq!(
        next_events(&reports, 2),
        ["app-stopped", "log-stopped"],
        "the guard stopped both"
    );
    let shown = fs::read_to_string(folder.path.join("stdout")).expect("the output");
    assert!(shown.contains("stub log line, arguments: stream --level info --style compact"));
}

#[test]
fn a_ctrl_c_at_the_terminal_stops_both() {
    let folder = TempFolder::new("apple-run-group");
    let _leftovers = Leftovers(folder.path.clone());
    let (mut tool, reports) = started_run(&folder.path);
    // A terminal sends SIGINT to the foreground group, here the tool's own: the guard is in a
    // group of its own, which the signal does not reach, so it can still stop the tools.
    send("-INT", &process_id(&tool).group());
    assert_eq!(finish(&mut tool).signal(), Some(SIGINT));
    assert_eq!(next_events(&reports, 2), ["app-stopped", "log-stopped"]);
}

/// A stub that wrote its process id is not running: the tool waits for both tools before it
/// ends, so once it has ended a tool it stopped is gone. A stub stopped before it wrote its id
/// has none to check.
fn assert_gone(root: &Path, name: &str) {
    if let Ok(id) = fs::read_to_string(root.join(format!("{name}.pid"))) {
        let id = ProcessId::parse(&id).expect("a process id");
        assert!(!is_running(id), "{name} still runs");
    }
}

#[test]
fn an_app_that_ends_stops_the_log() {
    let folder = TempFolder::new("apple-run-app-ends");
    let _leftovers = Leftovers(folder.path.clone());
    let (bin, app) = run_machine(&folder.path, Some(0), None);
    let _reports = events(&folder.path);
    let mut tool = start(&bin, &app, &folder.path, &["run", "mac"]);
    assert_eq!(finish(&mut tool).code(), Some(0));
    assert_gone(&folder.path, "log");
    let shown = fs::read_to_string(folder.path.join("stdout")).expect("the output");
    assert!(shown.contains("stub log line"), "{shown}");
}

#[test]
fn a_failed_app_is_exit_one() {
    let folder = TempFolder::new("apple-run-app-fails");
    let _leftovers = Leftovers(folder.path.clone());
    let (bin, app) = run_machine(&folder.path, Some(3), None);
    let _reports = events(&folder.path);
    let mut tool = start(&bin, &app, &folder.path, &["run", "mac"]);
    assert_eq!(finish(&mut tool).code(), Some(1));
    let said = fs::read_to_string(folder.path.join("stderr")).expect("the error output");
    assert_eq!(said, "the app ended with exit code 3\n");
    assert_gone(&folder.path, "log");
}

#[test]
fn a_log_that_fails_first_stops_the_app() {
    let folder = TempFolder::new("apple-run-log-fails");
    let _leftovers = Leftovers(folder.path.clone());
    let (bin, app) = run_machine(&folder.path, None, Some(2));
    let _reports = events(&folder.path);
    let mut tool = start(&bin, &app, &folder.path, &["run", "mac"]);
    assert_eq!(finish(&mut tool).code(), Some(1));
    let said = fs::read_to_string(folder.path.join("stderr")).expect("the error output");
    assert_eq!(
        said,
        "log stream ended with exit code 2 before the app did, and the app was stopped\n"
    );
    assert_gone(&folder.path, "app");
}

#[test]
fn a_refused_run_exits_two_or_64() {
    let folder = TempFolder::new("apple-run-refused");
    let (bin, app) = ios_machine(&folder.path);
    for (arguments, code, said) in [
        (
            vec!["run", "ios"],
            2,
            "an iPhone runs only a signed app, and an ad-hoc build is refused",
        ),
        (
            vec!["run", "ios", "--sign=Id"],
            64,
            "an iPhone build takes --sign and --profile together",
        ),
        (
            vec!["run", "mac", "--device=x"],
            64,
            "a Mac run has no device",
        ),
        (
            vec!["run", "ios-sim"],
            2,
            "no iOS Simulator is booted; boot one",
        ),
    ] {
        let output = framebind(&bin, &app, &arguments);
        assert_eq!(output.status.code(), Some(code), "{arguments:?}");
        assert!(text(&output.stderr).contains(said), "{arguments:?}");
        assert_eq!(text(&output.stdout), "", "{arguments:?}");
    }
    assert!(!folder.path.join("cargo.log").exists(), "a build started");
    assert!(!app.join("target/apple").exists());
}
