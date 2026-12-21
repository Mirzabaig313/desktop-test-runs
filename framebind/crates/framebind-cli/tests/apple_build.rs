//! The real binary's Apple build end to end on shell stubs of the Mac's tools, on a `PATH` the
//! test controls: what it prints on standard output and error, the exit codes, and that a signing
//! identity reaches `codesign` as one argument and no output, and that what a provisioning
//! profile holds is in no output and no file left behind. Mac only: on any other system the
//! build refuses before it runs a tool, which the unit tests cover through the fake.
#![cfg(target_os = "macos")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod support;
mod version;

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
