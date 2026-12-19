//! `doctor` and the app's platforms: an app without `ios` and `mac` reads the Apple rows as
//! not applicable and `--fix` installs no Apple target; an app without `android` reads the
//! Android rows so; outside an app and with no key nothing changes for an Android app.

use std::path::Path;

use super::{Machine, TARGET_LIST};
use crate::arguments::DoctorOptions;
use crate::doctor::{Check, Level, doctor};
use crate::pins::{ANDROID_TARGETS, RUST_VERSION};
use crate::project::platforms::Platforms;
use crate::system::Os;
use crate::system::fake::RunMode;

const APPLE_CHECKS: [Check; 7] = [
    Check::Xcode,
    Check::XcodeVersion,
    Check::XcodeTools,
    Check::AppleSdks,
    Check::AppleTargets,
    Check::SigningIdentities,
    Check::SimulatorRuntimes,
];

const ANDROID_CHECKS: [Check; 8] = [
    Check::Targets,
    Check::CargoNdk,
    Check::Jdk,
    Check::Sdk,
    Check::CommandLineTools,
    Check::Packages,
    Check::Licences,
    Check::Device,
];

const NO_APPLE: &str = "not applicable: the app's platforms do not include ios or mac";
const NO_ANDROID: &str = "not applicable: the app's platforms do not include android";

const APPLE_TOOLS: [&str; 4] = ["xcode-select", "xcodebuild", "xcrun", "security"];
const ANDROID_TOOLS: [&str; 2] = ["java", "adb"];

fn ran(machine: &Machine, name: &str) -> bool {
    machine
        .fake
        .invocations()
        .iter()
        .any(|run| run.program().file_name().is_some_and(|file| file == name))
}

/// The Apple part of a platforms list (`ios`, `mac`, `ios,mac`); none for an Android list.
fn apple_part(list: &str) -> Option<String> {
    let part = Platforms::parse(list).expect("a list").apple_list();
    (!part.is_empty()).then_some(part)
}

/// A Mac with an Android app whose platforms are `platforms` (none: no Apple file), whose Xcode
/// is not installed: `xcode-select -p` fails.
fn mac_without_xcode(platforms: Option<&str>) -> Machine {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.enter_app();
    if let Some(apple) = platforms.and_then(apple_part) {
        machine.add_apple_file(&apple);
    }
    let select = machine.apple_tool("xcode-select");
    machine.answer(
        &select,
        &["-p"],
        1,
        "",
        "xcode-select: error: no developer tools\n",
    );
    machine
}

/// A Mac in an app with no Android half: `platforms` is its list.
fn apple_only_app(platforms: &str) -> Machine {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = Path::new("/work/hello");
    machine
        .fake
        .current_folder("/work/hello/crates/hello")
        .file(
            &app.join("framebind-apple.properties"),
            format!(
                "apple.platforms = {platforms}\napple.id = com.example.hello\n\
                 apple.name = Hello\napple.crate = hello-apple\n"
            )
            .as_bytes(),
        )
        .file(
            &app.join("rust-toolchain.toml"),
            b"[toolchain]\nchannel = \"1.100.1\"\ntargets = []\n",
        );
    machine
}

#[test]
fn an_android_app_has_no_apple_rows() {
    for platforms in [Some("android"), None] {
        let machine = mac_without_xcode(platforms);
        let report = machine.report(true);
        for check in APPLE_CHECKS {
            let row = report.row(check);
            assert_eq!(row.level, Level::NotApplicable, "{platforms:?} {check:?}");
            assert_eq!(row.found, NO_APPLE, "{platforms:?} {check:?}");
            assert_eq!(row.fix, None, "{platforms:?} {check:?}");
        }
        for tool in APPLE_TOOLS {
            assert!(!ran(&machine, tool), "{platforms:?}: {tool} ran");
        }
        assert!(
            report.verdict().is_ok(),
            "{platforms:?}: {}",
            report.render()
        );
    }
}

#[test]
fn an_apple_app_still_fails_without_xcode() {
    for platforms in ["ios", "mac", "android,ios", "android,ios,mac"] {
        let report = mac_without_xcode(Some(platforms)).report(true);
        assert_eq!(report.row(Check::Xcode).level, Level::Fail, "{platforms}");
        assert!(report.verdict().is_err(), "{platforms}");
    }
}

#[test]
fn outside_an_app_apple_rows_run() {
    let mut machine = Machine::healthy(Os::MacOs);
    let select = machine.apple_tool("xcode-select");
    machine.answer(&select, &["-p"], 1, "", "");
    let report = machine.report(true);
    assert_eq!(report.row(Check::Xcode).level, Level::Fail);
}

#[test]
fn a_malformed_apple_file_fails_its_own_row() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.enter_app();
    machine.fake.file(
        Path::new("/work/hello/framebind-apple.properties"),
        b"apple.platforms = android\napple.id = com.example.hello\napple.name = Hello\n\
          apple.crate = hello-apple\n",
    );
    let report = machine.report(true);
    let row = report.row(Check::AppleSettings);
    assert_eq!(row.level, Level::Fail);
    assert_eq!(
        row.found,
        "apple.platforms in framebind-apple.properties is not ios, mac or ios,mac"
    );
    assert_eq!(
        row.fix.as_deref(),
        Some("Edit framebind-apple.properties as the line above says")
    );
    assert_eq!(report.row(Check::AppManifest).level, Level::Ok);
    // The Apple rows still run, since the file says an Apple half is there.
    assert_ne!(report.row(Check::Xcode).level, Level::NotApplicable);
}

#[test]
fn a_good_apple_file_has_an_ok_row() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.enter_app();
    machine.add_apple_file("ios");
    let report = machine.report(true);
    let row = report.row(Check::AppleSettings);
    assert_eq!(row.level, Level::Ok);
    assert!(
        row.found.contains("apple.crate are readable"),
        "{}",
        row.found
    );
}

#[test]
fn android_only_apps_have_no_settings_row() {
    let machine = mac_without_xcode(None);
    let report = machine.report(true);
    assert!(
        report
            .rows
            .iter()
            .all(|row| row.check != Check::AppleSettings),
        "{}",
        report.render()
    );
}

#[test]
fn apple_targets_follow_the_platforms() {
    let cases = [
        (
            "android,ios",
            "aarch64-apple-ios\naarch64-apple-ios-sim\n",
            Level::Ok,
        ),
        ("android,ios", "aarch64-apple-darwin\n", Level::Fail),
        ("android,mac", "aarch64-apple-darwin\n", Level::Ok),
        (
            "android,mac",
            "aarch64-apple-ios\naarch64-apple-ios-sim\n",
            Level::Fail,
        ),
        (
            "android,ios,mac",
            "aarch64-apple-ios\naarch64-apple-ios-sim\n",
            Level::Fail,
        ),
    ];
    for (platforms, listed, wanted) in cases {
        let mut machine = mac_without_xcode(Some(platforms));
        let rustup = machine.rustup();
        let listing = format!("{}\n{listed}", ANDROID_TARGETS.join("\n"));
        machine.answer(&rustup, &TARGET_LIST, 0, &listing, "");
        let report = machine.report(true);
        assert_eq!(
            report.row(Check::AppleTargets).level,
            wanted,
            "{platforms} {listed}"
        );
    }
}

#[test]
fn fix_adds_no_apple_target_for_android() {
    let mut machine = mac_without_xcode(Some("android"));
    let rustup = machine.rustup();
    // Nothing Apple is installed; the Android targets are.
    machine.answer(&rustup, &TARGET_LIST, 0, &ANDROID_TARGETS.join("\n"), "");
    machine.fake.input("n");
    let mut printed = String::new();
    let options = DoctorOptions {
        fix: true,
        offline: true,
    };
    let result = doctor(&options, false, &machine.fake, &mut |text| {
        printed.push_str(text);
        Ok(())
    });
    assert!(result.is_ok(), "{printed}");
    assert!(
        printed.contains("nothing doctor --fix can install"),
        "{printed}"
    );
    assert!(!printed.contains("apple"), "{printed}");
}

#[test]
fn a_new_toolchain_gets_platform_targets_only() {
    let cases = [
        ("android", vec![]),
        (
            "android,ios",
            vec!["aarch64-apple-ios", "aarch64-apple-ios-sim"],
        ),
        ("android,mac", vec!["aarch64-apple-darwin"]),
        (
            "android,ios,mac",
            vec![
                "aarch64-apple-ios",
                "aarch64-apple-ios-sim",
                "aarch64-apple-darwin",
            ],
        ),
    ];
    for (platforms, apple) in cases {
        let mut machine = mac_without_xcode(Some(platforms));
        let rustup = machine.rustup();
        machine.answer(
            &rustup,
            &["toolchain", "list"],
            0,
            "stable-aarch64-apple-darwin\n",
            "",
        );
        machine.fake.input("n");
        let mut printed = String::new();
        let options = DoctorOptions {
            fix: true,
            offline: true,
        };
        drop(doctor(&options, false, &machine.fake, &mut |text| {
            printed.push_str(text);
            Ok(())
        }));
        let mut targets: Vec<&str> = ANDROID_TARGETS.to_vec();
        targets.extend(apple);
        let line = format!(
            "rustup target add --toolchain {RUST_VERSION} {}",
            targets.join(" ")
        );
        assert!(printed.contains(&line), "{platforms}: {printed}");
        assert_eq!(
            printed.matches("rustup target add").count(),
            1,
            "{platforms}: {printed}"
        );
        assert!(
            machine
                .fake
                .recorded()
                .iter()
                .all(|(mode, _)| *mode != RunMode::Streamed)
        );
    }
}

#[test]
fn apple_only_apps_skip_the_android_rows() {
    for platforms in ["ios", "mac", "ios,mac"] {
        let mut machine = apple_only_app(platforms);
        // Neither a JDK nor an SDK on this Mac: an Android app would fail on both.
        let java = machine.tool(&machine.tools_bin.clone(), "java");
        machine.fake.remove(&java);
        let sdk = machine.sdk.clone();
        machine.fake.remove(&sdk);
        let report = machine.report(true);
        for check in ANDROID_CHECKS {
            let row = report.row(check);
            assert_eq!(row.level, Level::NotApplicable, "{platforms} {check:?}");
            assert_eq!(row.found, NO_ANDROID, "{platforms} {check:?}");
            assert_eq!(row.fix, None, "{platforms} {check:?}");
        }
        for check in [Check::AppVersion, Check::AppWrapper] {
            assert_eq!(report.row(check).level, Level::NotApplicable, "{platforms}");
        }
        assert_eq!(
            report.row(Check::AppManifest).level,
            Level::NotApplicable,
            "{platforms}"
        );
        assert_eq!(
            report.row(Check::AppleSettings).level,
            Level::Ok,
            "{platforms}"
        );
        for tool in ANDROID_TOOLS {
            assert!(!ran(&machine, tool), "{platforms}: {tool} ran");
        }
        assert!(report.verdict().is_ok(), "{platforms}: {}", report.render());
        assert_eq!(report.row(Check::Xcode).level, Level::Ok, "{platforms}");
    }
}

#[test]
fn an_apple_app_toolchain_gets_no_android_target() {
    let cases = [
        ("ios", vec!["aarch64-apple-ios", "aarch64-apple-ios-sim"]),
        ("mac", vec!["aarch64-apple-darwin"]),
        (
            "ios,mac",
            vec![
                "aarch64-apple-ios",
                "aarch64-apple-ios-sim",
                "aarch64-apple-darwin",
            ],
        ),
    ];
    for (platforms, targets) in cases {
        let mut machine = apple_only_app(platforms);
        let rustup = machine.rustup();
        machine.answer(
            &rustup,
            &["toolchain", "list"],
            0,
            "stable-aarch64-apple-darwin\n",
            "",
        );
        machine.fake.input("n");
        let mut printed = String::new();
        let options = DoctorOptions {
            fix: true,
            offline: true,
        };
        drop(doctor(&options, false, &machine.fake, &mut |text| {
            printed.push_str(text);
            Ok(())
        }));
        let line = format!(
            "rustup target add --toolchain {RUST_VERSION} {}",
            targets.join(" ")
        );
        assert!(printed.contains(&line), "{platforms}: {printed}");
        let listing = &printed[printed.find("runs these commands").expect("a listing")..];
        assert!(!listing.contains("android"), "{platforms}: {listing}");
    }
}

#[test]
fn off_a_mac_a_toolchain_adds_no_target() {
    let mut machine = Machine::healthy(Os::Linux);
    let app = Path::new("/work/hello");
    machine
        .fake
        .current_folder("/work/hello/crates/hello")
        .file(
            &app.join("framebind-apple.properties"),
            b"apple.platforms = ios\napple.id = com.example.hello\napple.name = Hello\n\
              apple.crate = hello-apple\n",
        );
    let rustup = machine.rustup();
    machine.answer(
        &rustup,
        &["toolchain", "list"],
        0,
        "stable-x86_64-unknown-linux-gnu\n",
        "",
    );
    machine.fake.input("n");
    let mut printed = String::new();
    let options = DoctorOptions {
        fix: true,
        offline: true,
    };
    drop(doctor(&options, false, &machine.fake, &mut |text| {
        printed.push_str(text);
        Ok(())
    }));
    assert!(
        printed.contains(&format!("rustup toolchain install {RUST_VERSION}")),
        "{printed}"
    );
    assert!(!printed.contains("rustup target add"), "{printed}");
}

/// A Mac with Xcode, in an Android app whose platforms are `list`.
fn app_with_platforms(list: &str) -> Machine {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.enter_app();
    if let Some(apple) = apple_part(list) {
        machine.add_apple_file(&apple);
    }
    machine
}

/// The SDK names the run asked `xcrun --sdk` for.
fn queried_sdks(machine: &Machine) -> Vec<String> {
    machine
        .fake
        .invocations()
        .iter()
        .filter(|run| {
            run.program()
                .file_name()
                .is_some_and(|name| name == "xcrun")
        })
        .filter_map(|run| {
            let words: Vec<String> = run
                .arguments()
                .iter()
                .map(|word| word.to_string_lossy().into_owned())
                .collect();
            (words.first().map(String::as_str) == Some("--sdk")).then(|| words[1].clone())
        })
        .collect()
}

fn break_sdks(machine: &mut Machine, sdks: &[&str]) {
    let xcrun = machine.apple_tool("xcrun");
    for sdk in sdks {
        machine.answer(&xcrun, &["--sdk", sdk, "--show-sdk-path"], 1, "", "");
    }
}

#[test]
fn the_sdk_row_follows_the_platforms() {
    let cases = [
        (
            "android,ios",
            vec!["macosx"],
            vec!["iphoneos", "iphonesimulator"],
        ),
        (
            "android,mac",
            vec!["iphoneos", "iphonesimulator"],
            vec!["macosx"],
        ),
        (
            "android,ios,mac",
            vec![],
            vec!["iphoneos", "iphonesimulator", "macosx"],
        ),
    ];
    for (platforms, broken, asked) in cases {
        let mut machine = app_with_platforms(platforms);
        break_sdks(&mut machine, &broken);
        let report = machine.report(true);
        assert_eq!(report.row(Check::AppleSdks).level, Level::Ok, "{platforms}");
        assert_eq!(queried_sdks(&machine), asked, "{platforms}");
    }
}

#[test]
fn a_missing_sdk_of_the_apps_platform_fails() {
    let mut machine = app_with_platforms("android,mac");
    break_sdks(&mut machine, &["macosx"]);
    assert_eq!(
        machine.report(true).row(Check::AppleSdks).level,
        Level::Fail
    );
    let mut machine = app_with_platforms("android,ios");
    break_sdks(&mut machine, &["iphoneos"]);
    assert_eq!(
        machine.report(true).row(Check::AppleSdks).level,
        Level::Fail
    );
}

#[test]
fn the_runtimes_row_needs_the_iphone() {
    let machine = app_with_platforms("android,mac");
    let report = machine.report(true);
    let row = report.row(Check::SimulatorRuntimes);
    assert_eq!(row.level, Level::NotApplicable);
    assert_eq!(
        row.found,
        "not applicable: the app's platforms do not include ios"
    );
    let simctl = machine.fake.invocations().iter().any(|run| {
        run.arguments()
            .first()
            .is_some_and(|word| word.to_string_lossy() == "simctl")
    });
    assert!(!simctl, "simctl ran for a Mac-only app");
    let report = app_with_platforms("android,ios").report(true);
    assert_eq!(report.row(Check::SimulatorRuntimes).level, Level::Ok);
}
