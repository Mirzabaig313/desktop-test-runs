//! `doctor --fix` and the Apple rows: it adds the Apple Rust targets through its existing kind
//! and consent, and nothing else; every other Apple row keeps its printed step.

use std::path::PathBuf;

use super::{Machine, TARGET_LIST};
use crate::arguments::DoctorOptions;
use crate::doctor::{Check, doctor};
use crate::exit::Failure;
use crate::pins::{ANDROID_TARGETS, APPLE_TARGETS, RUST_VERSION};
use crate::system::fake::{FakeSystem, RunMode};
use crate::system::{Captured, Invocation, Os};

const FIX: DoctorOptions = DoctorOptions {
    fix: true,
    offline: true,
};

struct FixRun {
    printed: String,
    result: Result<(), Failure>,
}

fn fix_on(fake: &FakeSystem) -> FixRun {
    let mut printed = String::new();
    let result = doctor(&FIX, false, fake, &mut |text| {
        printed.push_str(text);
        Ok(())
    });
    FixRun { printed, result }
}

fn streamed(fake: &FakeSystem) -> Vec<Invocation> {
    fake.recorded()
        .into_iter()
        .filter(|(mode, _)| *mode == RunMode::Streamed)
        .map(|(_, invocation)| invocation)
        .collect()
}

fn words(invocation: &Invocation) -> Vec<String> {
    invocation
        .arguments()
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect()
}

fn ok() -> Captured {
    Captured::exited(0, "", "")
}

fn target_add(targets: &[&str]) -> Vec<String> {
    let mut line = vec!["target", "add", "--toolchain", RUST_VERSION];
    line.extend_from_slice(targets);
    line.into_iter().map(str::to_owned).collect()
}

/// The Android targets are installed and the Apple ones listed in `installed` are too; the
/// `rustup target add` of `missing` succeeds, and the checks run again then find all three.
fn lack_apple_targets(machine: &mut Machine, installed: &[&str]) {
    let rustup = machine.rustup();
    let listing = format!("{}\n{}\n", ANDROID_TARGETS.join("\n"), installed.join("\n"));
    machine.answer(&rustup, &TARGET_LIST, 0, &listing, "");
    let missing: Vec<&str> = APPLE_TARGETS
        .into_iter()
        .filter(|target| !installed.contains(target))
        .collect();
    let program = rustup.to_str().expect("a test path is UTF-8").to_owned();
    machine
        .fake
        .answer(&program, &words_of(&target_add(&missing)), ok());
    let all = format!(
        "{}\n{}\n",
        ANDROID_TARGETS.join("\n"),
        APPLE_TARGETS.join("\n")
    );
    machine
        .fake
        .answer(&program, &TARGET_LIST, Captured::exited(0, &all, ""));
}

fn words_of(line: &[String]) -> Vec<&str> {
    line.iter().map(String::as_str).collect()
}

#[test]
fn fix_adds_the_missing_apple_targets_and_nothing_else() {
    let mut machine = Machine::healthy(Os::MacOs);
    lack_apple_targets(&mut machine, &["aarch64-apple-darwin"]);
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    assert!(run.result.is_ok(), "{:?}\n{}", run.result, run.printed);
    let ran = streamed(&machine.fake);
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(
        ran[0].program().file_name().and_then(|name| name.to_str()),
        Some("rustup")
    );
    assert_eq!(
        words(&ran[0]),
        target_add(&["aarch64-apple-ios", "aarch64-apple-ios-sim"])
    );
    assert!(
        run.printed.contains(
            "runs these commands, in order:\n  rustup target add --toolchain 1.100.1 \
             aarch64-apple-ios aarch64-apple-ios-sim\nRun these commands? [y/N] "
        ),
        "{}",
        run.printed
    );
    // The checks run again and find the targets.
    let (_, again) = run
        .printed
        .split_once("The checks, run again:\n")
        .expect("a second report");
    assert!(
        again.contains("ok   Apple targets: aarch64-apple-ios"),
        "{again}"
    );
}

#[test]
fn fix_adds_nothing_for_the_other_apple_rows() {
    let mut machine = Machine::healthy(Os::MacOs);
    // Every Apple row but the targets fails or warns.
    let select = machine.apple_tool("xcode-select");
    machine.answer(&select, &["-p"], 2, "", "");
    let security = machine.apple_tool("security");
    machine.answer(
        &security,
        &super::IDENTITY_ARGUMENTS,
        0,
        "     0 valid identities found\n",
        "",
    );
    let xcrun = machine.apple_tool("xcrun");
    machine.answer(
        &xcrun,
        &["simctl", "list", "runtimes"],
        0,
        "== Runtimes ==\n",
        "",
    );
    let report = machine.report(true);
    assert_eq!(report.row(Check::Xcode).install, None);
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    assert!(
        run.printed.contains("nothing doctor --fix can install\n"),
        "{}",
        run.printed
    );
    assert!(streamed(&machine.fake).is_empty());
    assert!(run.result.is_err(), "the Xcode row still fails");
}

#[test]
fn no_apple_row_but_the_targets_has_anything_to_install() {
    let mut machine = Machine::healthy(Os::MacOs);
    let xcrun = machine.apple_tool("xcrun");
    for tool in super::XCODE_TOOLS {
        machine.answer(&xcrun, &["--find", tool], 1, "", "");
    }
    for sdk in super::APPLE_SDKS {
        machine.answer(&xcrun, &["--sdk", sdk, "--show-sdk-path"], 1, "", "");
    }
    let build = machine.apple_tool("xcodebuild");
    machine.answer(&build, &["-version"], 0, "Xcode 15.0\n", "");
    let report = machine.report(true);
    for check in [
        Check::Xcode,
        Check::XcodeVersion,
        Check::XcodeTools,
        Check::AppleSdks,
        Check::SigningIdentities,
        Check::SimulatorRuntimes,
    ] {
        assert_eq!(report.row(check).install, None, "{check:?}");
    }
}

#[test]
fn a_missing_toolchain_installs_the_apple_targets_with_it_on_a_mac() {
    let mut machine = Machine::healthy(Os::MacOs);
    let rustup = machine.rustup();
    machine.answer(
        &rustup,
        &["toolchain", "list"],
        0,
        "stable-aarch64-apple-darwin\n",
        "",
    );
    let program = rustup.to_str().expect("a test path is UTF-8").to_owned();
    let mut targets: Vec<&str> = ANDROID_TARGETS.to_vec();
    targets.extend(APPLE_TARGETS);
    machine
        .fake
        .answer(&program, &["toolchain", "install", RUST_VERSION], ok());
    machine
        .fake
        .answer(&program, &words_of(&target_add(&targets)), ok());
    machine.fake.answer(
        &program,
        &["toolchain", "list"],
        Captured::exited(0, "1.100.1-aarch64-apple-darwin\n", ""),
    );
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    assert!(run.result.is_ok(), "{:?}\n{}", run.result, run.printed);
    let ran = streamed(&machine.fake);
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert_eq!(words(&ran[0]), ["toolchain", "install", RUST_VERSION]);
    assert_eq!(words(&ran[1]), target_add(&targets));
}

#[test]
fn off_a_mac_no_apple_target_is_installed_or_offered() {
    for os in [Os::Linux, Os::Windows] {
        let mut machine = Machine::healthy(os);
        let rustup = machine.rustup();
        // Only the Android targets: a Mac would fail the Apple row here.
        let android = format!("{}\n", ANDROID_TARGETS.join("\n"));
        machine.answer(&rustup, &TARGET_LIST, 0, &android, "");
        machine.answer(&rustup, &["toolchain", "list"], 0, "stable-x86_64\n", "");
        let program = rustup.to_str().expect("a test path is UTF-8").to_owned();
        machine
            .fake
            .answer(&program, &["toolchain", "install", RUST_VERSION], ok());
        machine
            .fake
            .answer(&program, &words_of(&target_add(&ANDROID_TARGETS)), ok());
        machine.fake.input("y");
        let run = fix_on(&machine.fake);
        let ran = streamed(&machine.fake);
        // The toolchain and the Android targets, and nothing else.
        assert_eq!(ran.len(), 2, "{os:?}: {ran:?}");
        assert_eq!(
            words(&ran[0]),
            ["toolchain", "install", RUST_VERSION],
            "{os:?}"
        );
        assert_eq!(words(&ran[1]), target_add(&ANDROID_TARGETS), "{os:?}");
        for step in ran {
            let line = words(&step).join(" ");
            assert!(!line.contains("apple"), "{os:?}: {line}");
        }
        assert!(!run.printed.contains("apple"), "{os:?}: {}", run.printed);
    }
}

#[test]
fn the_fix_output_holds_no_identity_name_or_hash() {
    let mut machine = Machine::healthy(Os::MacOs);
    lack_apple_targets(&mut machine, &[]);
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    for secret in ["Jane", "Doe", "TEAM123456", "0A1B2C3D", "FEDCBA98"] {
        assert!(!run.printed.contains(secret), "{secret} in {}", run.printed);
    }
}

#[test]
fn the_apple_fix_runs_in_the_rust_folder_without_input() {
    let mut machine = Machine::healthy(Os::MacOs);
    lack_apple_targets(&mut machine, &[]);
    machine.fake.input("y");
    fix_on(&machine.fake);
    let ran = streamed(&machine.fake);
    assert_eq!(ran.len(), 1);
    assert!(!ran[0].reads_input());
    assert_eq!(ran[0].folder(), PathBuf::from("/work"));
}
