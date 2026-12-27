//! `build` through the fake system: the steps' order, the Gradle line, the ABIs and every exit
//! code.

use std::path::{Path, PathBuf};

use super::{bad_lines, build, debug_key};
use crate::arguments::{Abi, BuildOptions, Profile};
use crate::binary::MAX_PIECE_BYTES;
use crate::exit::{Failure, Outcome};
use crate::pins::FRAMEWORK_VERSION;
use crate::system::fake::{FakeSystem, RunMode};
use crate::system::{BATCH_SPECIAL_CHARACTERS, Captured, Invocation, Os};
use crate::tools::{batch_name, exe_name};

const SERIAL: &str = "R5CT";
const PKGID: [&str; 4] = ["pkgid", "--locked", "--offline", "framebind-android"];

/// The Gradle line `scripts/build-android-test.sh` expects of its release build
/// (`release --abi x86_64 --allow-screenshots`), less the script's `-p <root>`.
const SCRIPT_RELEASE_LINE: [&str; 3] = [
    "-Pframebind.allowScreenshots=true",
    "-Pframebind.abis=x86_64",
    "assembleRelease",
];

/// An app at `/work/hello` (Windows: `C:\work\hello`, the current folder) with every tool,
/// its lock, and the plugin line at the tool's version.
pub(crate) struct Machine {
    pub(crate) os: Os,
    pub(crate) fake: FakeSystem,
    pub(crate) app: PathBuf,
    sdk: PathBuf,
    cargo: PathBuf,
}

impl Machine {
    pub(crate) fn new(os: Os) -> Self {
        let (app, sdk, cargo_bin) = match os {
            Os::Windows => (r"C:\work\hello", r"C:\sdk", r"C:\Users\me\.cargo\bin"),
            _ => ("/work/hello", "/sdk", "/home/me/.cargo/bin"),
        };
        // The app's folder as the code under test prints it: each part joined by the separator of
        // the machine the tests run on.
        let app: PathBuf = Path::new(app).components().collect();
        let sdk = PathBuf::from(sdk);
        let cargo = Path::new(cargo_bin).join(exe_name(os, "cargo"));
        let mut fake = FakeSystem::new(os);
        fake.current_folder(app.to_str().expect("UTF-8"))
            .variable("PATH", cargo_bin)
            .variable("ANDROID_HOME", sdk.to_str().expect("UTF-8"))
            .file(
                &app.join("framebind-app.properties"),
                b"app.android.id = com.example.hello\napp.android.project = android\n\
                  app.rust.workspace = .\n",
            )
            .file(&app.join("Cargo.toml"), b"")
            .file(&app.join("Cargo.lock"), b"")
            .file(&app.join("android").join("settings.gradle.kts"), b"")
            .file(
                &app.join("android").join("build.gradle.kts"),
                format!("plugins {{\n    id(\"dev.framebind.app\") version \"{FRAMEWORK_VERSION}\"\n}}\n")
                    .as_bytes(),
            )
            .executable(&app.join("android").join(batch_name(os, "gradlew")))
            .executable(&cargo)
            .executable(
                &sdk.join("build-tools")
                    .join("36.0.0")
                    .join(exe_name(os, "zipalign")),
            )
            .executable(&sdk.join("platform-tools").join(exe_name(os, "adb")));
        let mut machine = Self {
            os,
            fake,
            app,
            sdk,
            cargo,
        };
        machine.answer_cargo(&["fetch", "--locked"], 0);
        let pkgid = format!("path+file:///x#framebind-android@{FRAMEWORK_VERSION}\n");
        let cargo = machine.text(&machine.cargo);
        machine
            .fake
            .answer(&cargo, &PKGID, Captured::exited(0, &pkgid, ""));
        for profile in ["debug", "release"] {
            let apk = machine.apk(profile);
            machine.fake.file(&apk, b"");
            let zipalign = machine.text(&machine.zipalign());
            let apk_text = machine.text(&apk);
            machine.fake.answer(
                &zipalign,
                &["-c", "-P", "16", "-v", "4", &apk_text],
                Captured::exited(0, "Verification succesful\n", ""),
            );
        }
        machine
    }

    pub(crate) fn text(&self, path: &Path) -> String {
        path.to_str().expect("a test path is UTF-8").to_owned()
    }

    fn gradlew(&self) -> PathBuf {
        self.app
            .join("android")
            .join(batch_name(self.os, "gradlew"))
    }

    fn zipalign(&self) -> PathBuf {
        self.sdk
            .join("build-tools")
            .join("36.0.0")
            .join(exe_name(self.os, "zipalign"))
    }

    pub(crate) fn adb(&self) -> PathBuf {
        self.sdk
            .join("platform-tools")
            .join(exe_name(self.os, "adb"))
    }

    pub(crate) fn apk(&self, profile: &str) -> PathBuf {
        self.app
            .join("android")
            .join("app")
            .join("build")
            .join("outputs")
            .join("apk")
            .join(profile)
            .join(format!("app-{profile}.apk"))
    }

    fn answer_cargo(&mut self, arguments: &[&str], code: i32) {
        let cargo = self.text(&self.cargo);
        self.fake
            .replace_answer(&cargo, arguments, Captured::exited(code, "", ""));
    }

    pub(crate) fn answer_gradle(&mut self, arguments: &[&str], code: i32) {
        let gradlew = self.text(&self.gradlew());
        self.fake
            .replace_answer(&gradlew, arguments, Captured::exited(code, "", ""));
    }

    pub(crate) fn answer_adb(&mut self, arguments: &[&str], output: &str) {
        let adb = self.text(&self.adb());
        self.fake
            .replace_answer(&adb, arguments, Captured::exited(0, output, ""));
    }

    fn build(&self, options: &BuildOptions) -> Result<PathBuf, Failure> {
        build(options, false, &self.fake)
    }

    /// Each run's program file name and arguments, in order.
    pub(crate) fn runs(&self) -> Vec<(String, Vec<String>)> {
        self.fake.invocations().iter().map(described).collect()
    }

    /// The streamed run of the Gradle wrapper.
    fn gradle_run(&self) -> Option<Invocation> {
        self.fake
            .recorded()
            .into_iter()
            .find(|(_, invocation)| invocation.program() == self.gradlew())
            .map(|(mode, invocation)| {
                assert_eq!(
                    mode,
                    RunMode::Streamed,
                    "Gradle's output reaches the terminal"
                );
                invocation
            })
    }
}

pub(crate) fn described(invocation: &Invocation) -> (String, Vec<String>) {
    let name = invocation
        .program()
        .to_string_lossy()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_owned();
    let arguments = invocation
        .arguments()
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    (name, arguments)
}

fn arguments_of(invocation: &Invocation) -> Vec<String> {
    described(invocation).1
}

fn debug_options(abi: Abi) -> BuildOptions {
    BuildOptions {
        abi,
        ..BuildOptions::default()
    }
}

fn assert_failure(result: Result<PathBuf, Failure>, outcome: Outcome, message: &str) {
    let failure = result.expect_err("refused");
    assert_eq!(failure.outcome(), outcome);
    assert_eq!(failure.message(), Some(message));
}

#[test]
fn a_debug_certificate_is_found_wherever_it_lies() {
    let mut machine = Machine::new(Os::Linux);
    let apk = machine.apk("release");
    for (owner, wanted) in [
        (&b"\x06\x03\x55\x04\x03\x0c\x0dAndroid Debug"[..], true),
        (&b"\x06\x03\x55\x04\x03\x13\x0dAndroid Debug"[..], true),
        (&b"\x06\x03\x55\x04\x03\x0c\x0aExample Co"[..], false),
        // The words alone, in a text of the app, are no certificate.
        (&b"Android Debug"[..], false),
    ] {
        for before in [0, MAX_PIECE_BYTES - 10, MAX_PIECE_BYTES] {
            let mut bytes = vec![b'P'; before];
            bytes.extend_from_slice(owner);
            bytes.extend_from_slice(&[0; 40]);
            machine.fake.file(&apk, &bytes);
            let found = debug_key::signed_with(&machine.fake, &apk).expect("read");
            assert_eq!(found, wanted, "{owner:?} after {before}");
        }
    }
}

#[test]
fn the_gradle_line_matches_the_script() {
    let mut machine = Machine::new(Os::Linux);
    machine.answer_gradle(&SCRIPT_RELEASE_LINE, 0);
    let options = BuildOptions {
        profile: Profile::Release,
        abi: Abi::X86_64,
        allow_screenshots: true,
        gradle_arguments: Vec::new(),
        ..BuildOptions::default()
    };
    assert_eq!(machine.build(&options), Ok(machine.apk("release")));
    let gradle = machine.gradle_run().expect("Gradle ran");
    assert_eq!(arguments_of(&gradle), SCRIPT_RELEASE_LINE);
    assert_eq!(
        gradle.folder(),
        Path::new("/work/hello/android"),
        "the Gradle root is the working folder, not a -p argument"
    );
}

#[test]
fn the_default_is_a_debug_arm64_build() {
    let mut machine = Machine::new(Os::MacOs);
    let line = ["-Pframebind.abis=arm64-v8a", "assembleDebug"];
    machine.answer_gradle(&line, 0);
    assert_eq!(
        machine.build(&BuildOptions::default()),
        Ok(machine.apk("debug"))
    );
    assert_eq!(arguments_of(&machine.gradle_run().expect("ran")), line);
}

#[test]
fn arguments_after_the_separator_precede_the_task() {
    let mut machine = Machine::new(Os::Linux);
    let line = [
        "-Pframebind.abis=arm64-v8a",
        "--offline",
        "--init-script",
        "/tmp/repos.gradle",
        "assembleDebug",
    ];
    machine.answer_gradle(&line, 0);
    let options = BuildOptions {
        gradle_arguments: line[1..4].iter().map(|word| (*word).to_owned()).collect(),
        ..BuildOptions::default()
    };
    assert!(machine.build(&options).is_ok());
    assert_eq!(arguments_of(&machine.gradle_run().expect("ran")), line);
}

#[test]
fn all_builds_both_abis() {
    let mut machine = Machine::new(Os::Linux);
    machine.answer_gradle(&["-Pframebind.abis=arm64-v8a,x86_64", "assembleDebug"], 0);
    assert!(machine.build(&debug_options(Abi::All)).is_ok());
}

#[test]
fn device_asks_the_one_device() {
    let mut machine = Machine::new(Os::Linux);
    machine.answer_adb(
        &["devices"],
        &format!("List of devices attached\nold\toffline\n{SERIAL}\tdevice\n\n"),
    );
    machine.answer_adb(
        &["-s", SERIAL, "shell", "getprop", "ro.product.cpu.abi"],
        "x86_64\r\n",
    );
    machine.answer_gradle(&["-Pframebind.abis=x86_64", "assembleDebug"], 0);
    assert!(machine.build(&debug_options(Abi::Device)).is_ok());
    let runs = machine.runs();
    assert_eq!(runs[0], ("adb".to_owned(), vec!["devices".to_owned()]));
    assert_eq!(runs[1].1[..2], ["-s", SERIAL]);
}

#[test]
fn two_devices_without_a_choice_is_setup() {
    let mut machine = Machine::new(Os::Linux);
    machine.answer_adb(
        &["devices"],
        "List of devices attached\na\tdevice\nb\tdevice\n",
    );
    assert_failure(
        machine.build(&debug_options(Abi::Device)),
        Outcome::Setup,
        "--abi device needs exactly one attached device, and adb lists more than one; \
         unplug the others or give the ABI with --abi",
    );
    assert_eq!(machine.runs().len(), 1, "nothing runs after adb devices");
}

#[test]
fn no_device_is_setup() {
    let mut machine = Machine::new(Os::Linux);
    machine.answer_adb(&["devices"], "List of devices attached\nold\toffline\n");
    assert_failure(
        machine.build(&debug_options(Abi::Device)),
        Outcome::Setup,
        "--abi device needs exactly one attached device, and adb lists none ready; connect \
         one or give the ABI with --abi",
    );
}

#[test]
fn an_unauthorized_device_names_usb_debugging() {
    let mut machine = Machine::new(Os::Linux);
    machine.answer_adb(&["devices"], "List of devices attached\nx\tunauthorized\n");
    assert_failure(
        machine.build(&debug_options(Abi::Device)),
        Outcome::Setup,
        "the attached device is not authorized: allow USB debugging on the device",
    );
}

#[test]
fn another_device_abi_is_setup_without_quoting_it() {
    let mut machine = Machine::new(Os::Linux);
    machine.answer_adb(&["devices"], &format!("{SERIAL}\tdevice\n"));
    machine.answer_adb(
        &["-s", SERIAL, "shell", "getprop", "ro.product.cpu.abi"],
        "armeabi-v7a\n",
    );
    assert_failure(
        machine.build(&debug_options(Abi::Device)),
        Outcome::Setup,
        "the device's ABI is not arm64-v8a or x86_64, the two a build makes",
    );
}

#[test]
fn a_blank_device_abi_is_a_step_failure() {
    let getprop = ["-s", SERIAL, "shell", "getprop", "ro.product.cpu.abi"];
    for (code, printed) in [(1, "x86_64\n"), (0, "\r\n  \r\n")] {
        let mut machine = Machine::new(Os::Linux);
        machine.answer_adb(&["devices"], &format!("{SERIAL}\tdevice\n"));
        let adb = machine.text(&machine.adb());
        machine
            .fake
            .replace_answer(&adb, &getprop, Captured::exited(code, printed, ""));
        assert_failure(
            machine.build(&debug_options(Abi::Device)),
            Outcome::StepFailed,
            "adb did not report the device's ABI",
        );
        assert_eq!(machine.runs().len(), 2, "nothing runs after getprop");
    }
}

#[test]
fn a_failed_adb_devices_is_a_step_failure() {
    let mut machine = Machine::new(Os::Linux);
    let adb = machine.text(&machine.adb());
    machine
        .fake
        .answer(&adb, &["devices"], Captured::exited(1, "", "error\n"));
    assert_failure(
        machine.build(&debug_options(Abi::Device)),
        Outcome::StepFailed,
        "adb devices failed",
    );
}

#[test]
fn no_lock_makes_one_first() {
    let mut machine = Machine::new(Os::Linux);
    machine.fake.remove(Path::new("/work/hello/Cargo.lock"));
    machine.answer_cargo(&["generate-lockfile"], 0);
    machine.answer_gradle(&["-Pframebind.abis=arm64-v8a", "assembleDebug"], 0);
    assert!(machine.build(&BuildOptions::default()).is_ok());
    let runs = machine.runs();
    assert_eq!(runs[0].1, ["generate-lockfile"]);
    assert_eq!(runs[1].1, ["fetch", "--locked"]);
}

#[test]
fn a_failed_lockfile_is_a_step_failure() {
    let mut machine = Machine::new(Os::Linux);
    machine.fake.remove(Path::new("/work/hello/Cargo.lock"));
    machine.answer_cargo(&["generate-lockfile"], 101);
    assert_failure(
        machine.build(&BuildOptions::default()),
        Outcome::StepFailed,
        "cargo generate-lockfile failed in the folder app.rust.workspace names; its error is \
         above",
    );
    assert_eq!(machine.runs().len(), 1);
}

#[test]
fn fetch_runs_before_gradle() {
    let mut machine = Machine::new(Os::Linux);
    machine.answer_gradle(&["-Pframebind.abis=arm64-v8a", "assembleDebug"], 0);
    assert!(machine.build(&BuildOptions::default()).is_ok());
    let recorded = machine.fake.recorded();
    let names: Vec<(String, Vec<String>)> = machine.runs();
    assert_eq!(names[0].1, ["fetch", "--locked"]);
    assert_eq!(names[1].1, PKGID);
    assert_eq!(names[2].0, "gradlew");
    assert_eq!(names[3].0, "zipalign");
    let (mode, fetch) = &recorded[0];
    assert_eq!(*mode, RunMode::Streamed);
    assert_eq!(fetch.folder(), Path::new("/work/hello"));
    assert!(
        fetch
            .variables_set()
            .contains(&("RUSTUP_AUTO_INSTALL".to_owned(), "0".into())),
        "cargo never installs a toolchain"
    );
}

#[test]
fn a_failed_fetch_stops_before_gradle() {
    let mut machine = Machine::new(Os::Linux);
    machine.answer_cargo(&["fetch", "--locked"], 101);
    assert_failure(
        machine.build(&BuildOptions::default()),
        Outcome::StepFailed,
        "cargo fetch --locked failed in the folder app.rust.workspace names; its error is above",
    );
    assert_eq!(machine.runs().len(), 1);
}

#[test]
fn a_version_mismatch_stops_before_gradle() {
    let mut machine = Machine::new(Os::Linux);
    let cargo = machine.text(&machine.cargo);
    machine.fake.replace_answer(
        &cargo,
        &PKGID,
        Captured::exited(0, "path+file:///x#framebind-android@0.0.9\n", ""),
    );
    machine.fake.file(
        Path::new("/work/hello/android/build.gradle.kts"),
        b"plugins {\n    id(\"dev.framebind.app\") version \"0.0.9\"\n}\n",
    );
    let failure = machine
        .build(&BuildOptions::default())
        .expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert!(machine.gradle_run().is_none(), "Gradle never ran");
}

#[test]
fn windows_runs_the_batch_wrapper() {
    let mut machine = Machine::new(Os::Windows);
    let line = ["-Pframebind.abis=arm64-v8a", "--offline", "assembleDebug"];
    machine.answer_gradle(&line, 0);
    let options = BuildOptions {
        gradle_arguments: vec!["--offline".to_owned()],
        ..BuildOptions::default()
    };
    assert_eq!(machine.build(&options), Ok(machine.apk("debug")));
    let gradle = machine.gradle_run().expect("ran");
    assert!(gradle.program().ends_with("gradlew.bat"));
    assert_eq!(arguments_of(&gradle), line);
    assert_eq!(gradle.folder(), machine.app.join("android"));
    assert_eq!(machine.runs()[0].0, "cargo.exe");
}

#[test]
fn a_batch_argument_with_a_caret_is_refused() {
    let machine = Machine::new(Os::Windows);
    let options = BuildOptions {
        gradle_arguments: vec!["-Pmessage=a^b".to_owned()],
        ..BuildOptions::default()
    };
    assert_failure(
        machine.build(&options),
        Outcome::BadArguments,
        "an argument after -- holds a character a batch file cannot take safely \
         (% \" ^ & | < > ! or a line break)",
    );
    assert!(machine.runs().is_empty(), "nothing runs");
}

#[test]
fn every_batch_character_is_refused_on_windows() {
    for special in BATCH_SPECIAL_CHARACTERS {
        let machine = Machine::new(Os::Windows);
        let options = BuildOptions {
            gradle_arguments: vec![format!("-Px=a{special}b")],
            ..BuildOptions::default()
        };
        let failure = machine.build(&options).expect_err("refused");
        assert_eq!(failure.outcome(), Outcome::BadArguments, "{special:?}");
        assert!(machine.runs().is_empty(), "{special:?}");
    }
}

#[test]
fn a_caret_reaches_a_unix_wrapper_unchanged() {
    let mut machine = Machine::new(Os::Linux);
    let line = [
        "-Pframebind.abis=arm64-v8a",
        "-Pmessage=a^b",
        "assembleDebug",
    ];
    machine.answer_gradle(&line, 0);
    let options = BuildOptions {
        gradle_arguments: vec![line[1].to_owned()],
        ..BuildOptions::default()
    };
    assert!(machine.build(&options).is_ok());
}

#[test]
fn a_wrapper_path_with_an_ampersand_is_setup() {
    let mut machine = Machine::new(Os::Windows);
    let app = PathBuf::from(r"C:\work\a&b");
    machine
        .fake
        .current_folder(r"C:\work\a&b")
        .file(
            &app.join("framebind-app.properties"),
            b"app.android.id = com.example.hello\napp.android.project = android\n\
              app.rust.workspace = .\n",
        )
        .file(&app.join("Cargo.toml"), b"")
        .file(&app.join("android").join("settings.gradle.kts"), b"")
        .executable(&app.join("android").join("gradlew.bat"));
    assert_failure(
        machine.build(&BuildOptions::default()),
        Outcome::Setup,
        "the path of the app's gradlew.bat holds a character a batch file cannot take safely \
         (% \" ^ & | < > ! or a line break); move it to a path without one",
    );
    assert!(machine.runs().is_empty());
}

#[test]
fn a_misaligned_apk_fails_the_step() {
    let mut machine = Machine::new(Os::Linux);
    machine.answer_gradle(&["-Pframebind.abis=arm64-v8a", "assembleDebug"], 0);
    let zipalign = machine.text(&machine.zipalign());
    let apk = machine.text(&machine.apk("debug"));
    machine.fake.replace_answer(
        &zipalign,
        &["-c", "-P", "16", "-v", "4", &apk],
        Captured::exited(
            1,
            "  4096 lib/arm64-v8a/libx.so (BAD - 4096)\nVerification FAILED\n",
            "",
        ),
    );
    assert_failure(
        machine.build(&BuildOptions::default()),
        Outcome::StepFailed,
        &format!("{apk} is not aligned for 16 KB pages (zipalign -c -P 16 -v 4)"),
    );
}

#[test]
fn only_the_bad_lines_are_kept() {
    let captured = Captured::exited(
        1,
        "Verifying alignment of x.apk (4)...\r\n  4096 lib/a.so (BAD - 4096)\r\nVerification \
         FAILED\r\n",
        "  8192 lib/b.so (BAD - 8192)\n",
    );
    assert_eq!(
        bad_lines(&captured),
        "  4096 lib/a.so (BAD - 4096)\n  8192 lib/b.so (BAD - 8192)\n"
    );
    assert_eq!(bad_lines(&Captured::exited(1, "nothing\n", "")), "");
}

#[test]
fn a_missing_apk_fails_the_step() {
    let mut machine = Machine::new(Os::Linux);
    machine.answer_gradle(&["-Pframebind.abis=arm64-v8a", "assembleDebug"], 0);
    let apk = machine.apk("debug");
    machine.fake.remove(&apk);
    assert_failure(
        machine.build(&BuildOptions::default()),
        Outcome::StepFailed,
        &format!("the build made no APK at {}", apk.display()),
    );
    assert!(!machine.runs().iter().any(|(name, _)| name == "zipalign"));
}

#[test]
fn a_nested_module_names_its_apk() {
    let mut machine = Machine::new(Os::Linux);
    machine.fake.file(
        Path::new("/work/hello/framebind-app.properties"),
        b"app.android.id = com.example.hello\napp.android.project = ./android\n\
          app.android.module = :apps:shell\napp.rust.workspace = sub/..\n",
    );
    let apk = Path::new("/work/hello/android/apps/shell/build/outputs/apk/debug/shell-debug.apk");
    machine.fake.file(apk, b"");
    machine.fake.answer(
        "/sdk/build-tools/36.0.0/zipalign",
        &["-c", "-P", "16", "-v", "4", apk.to_str().expect("UTF-8")],
        Captured::exited(0, "", ""),
    );
    machine.answer_gradle(&["-Pframebind.abis=arm64-v8a", "assembleDebug"], 0);
    assert_eq!(
        machine.build(&BuildOptions::default()),
        Ok(apk.to_path_buf())
    );
    assert_eq!(
        machine.fake.invocations()[0].folder(),
        Path::new("/work/hello"),
        "sub/.. is the app's folder, as the script's cd reads it"
    );
}

#[test]
fn no_sdk_is_setup() {
    let mut machine = Machine::new(Os::Linux);
    machine.fake.variable("ANDROID_HOME", "");
    assert_failure(
        machine.build(&BuildOptions::default()),
        Outcome::Setup,
        "no Android SDK: set sdk.dir in the local.properties of the folder \
         app.android.project names, or ANDROID_HOME; framebind doctor shows how",
    );
    assert!(machine.runs().is_empty());
}

#[test]
fn each_missing_part_is_setup_before_any_run() {
    let cases: [(&str, &str); 5] = [
        (
            "/work/hello/android/settings.gradle.kts",
            "the folder app.android.project names has no settings.gradle.kts",
        ),
        (
            "/work/hello/Cargo.toml",
            "the folder app.rust.workspace names has no Cargo.toml",
        ),
        (
            "/sdk/build-tools/36.0.0/zipalign",
            "the SDK has no zipalign of build-tools 36.0.0; framebind doctor shows how to \
             install it",
        ),
        (
            "/home/me/.cargo/bin/cargo",
            "cargo is not on PATH or in ~/.cargo/bin; framebind doctor shows how to install it",
        ),
        (
            "/work/hello/android/gradlew",
            "the folder app.android.project names has no executable gradlew",
        ),
    ];
    for (removed, message) in cases {
        let mut machine = Machine::new(Os::Linux);
        machine.fake.remove(Path::new(removed));
        assert_failure(
            machine.build(&BuildOptions::default()),
            Outcome::Setup,
            message,
        );
        assert!(machine.runs().is_empty(), "{removed}");
    }
}

#[test]
fn windows_without_gradlew_bat_is_setup() {
    let mut machine = Machine::new(Os::Windows);
    let gradlew = machine.gradlew();
    machine
        .fake
        .remove(&gradlew)
        .executable(&machine.app.join("android").join("gradlew"));
    assert_failure(
        machine.build(&BuildOptions::default()),
        Outcome::Setup,
        "the folder app.android.project names has no gradlew.bat",
    );
    assert!(machine.runs().is_empty());
}

#[test]
fn no_adb_is_setup_for_the_device_abi() {
    let mut machine = Machine::new(Os::Linux);
    let adb = machine.adb();
    machine.fake.remove(&adb);
    assert_failure(
        machine.build(&debug_options(Abi::Device)),
        Outcome::Setup,
        "--abi device needs adb, which is not in the SDK's platform-tools or on PATH",
    );
}

#[test]
fn gradle_failure_is_a_step_failure() {
    let mut machine = Machine::new(Os::Linux);
    machine.answer_gradle(&["-Pframebind.abis=arm64-v8a", "assembleDebug"], 3);
    assert_failure(
        machine.build(&BuildOptions::default()),
        Outcome::StepFailed,
        "the Gradle build failed; its error is above",
    );
    assert!(!machine.runs().iter().any(|(name, _)| name == "zipalign"));
}
