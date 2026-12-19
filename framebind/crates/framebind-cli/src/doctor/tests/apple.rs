//! The Apple rows: each `fail` and `warn` row with its fix line, the dependent rows that wait
//! for Xcode, the identity row's privacy, and the rows' "not applicable on this OS" off a Mac.
//! The tool outputs the fixtures hold are the forms these tools print, unchecked here: the
//! controller's read-only run of `framebind doctor` on this Mac is their check.

use std::path::Path;

use super::{
    APPLE_SDKS, IDENTITIES, IDENTITY_ARGUMENTS, Machine, RUNTIMES, TARGET_LIST, XCODE_DEVELOPER,
    XCODE_TOOLS, assert_fails_with,
};
use crate::doctor::{Check, Level, Report};
use crate::pins::APPLE_TARGETS;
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

/// The fix line of the Xcode rows (spec 4.3).
const INSTALL_XCODE: &str = "Install Xcode from the App Store, then run Xcode once";

/// Whether the fake ran a program of this name.
fn ran(machine: &Machine, name: &str) -> bool {
    machine
        .fake
        .invocations()
        .iter()
        .any(|run| run.program().file_name().is_some_and(|file| file == name))
}

fn level(report: &Report, check: Check) -> Level {
    report.row(check).level
}

fn found(report: &Report, check: Check) -> &str {
    &report.row(check).found
}

// --- Not applicable off a Mac ---------------------------------------------------------------

#[test]
fn every_apple_row_is_not_applicable_off_a_mac() {
    for os in [Os::Linux, Os::Windows] {
        let mut machine = Machine::healthy(os);
        // The tools are there, so a row that ran them would show it.
        for name in ["xcode-select", "xcodebuild", "xcrun", "security"] {
            machine.apple_tool(name);
        }
        let report = machine.report(true);
        for check in APPLE_CHECKS {
            let row = report.row(check);
            assert_eq!(row.level, Level::NotApplicable, "{os:?} {check:?}");
            assert_eq!(row.found, "not applicable on this OS", "{os:?} {check:?}");
            assert_eq!(row.fix, None, "{os:?} {check:?}");
        }
        for name in ["xcode-select", "xcodebuild", "xcrun", "security"] {
            assert!(!ran(&machine, name), "{os:?}: {name} ran");
        }
        assert!(report.verdict().is_ok(), "{os:?}");
    }
}

#[test]
fn a_not_applicable_row_prints_its_own_word() {
    let report = Machine::healthy(Os::Linux).report(true);
    assert!(
        report
            .render()
            .contains("n/a  Xcode: not applicable on this OS\n"),
        "{}",
        report.render()
    );
}

#[test]
fn a_healthy_mac_prints_every_apple_row() {
    let report = Machine::healthy(Os::MacOs).report(true);
    let text = report.render();
    for line in [
        "ok   Xcode: selected with xcode-select\n",
        "ok   Xcode version: 26.1\n",
        "ok   Command-line tools: swiftc, actool, codesign and lipo\n",
        "ok   Apple SDKs: iphoneos, iphonesimulator and macosx\n",
        "ok   Apple targets: aarch64-apple-ios, aarch64-apple-ios-sim and aarch64-apple-darwin\n",
        "ok   signing identities: Apple Development: 1, Apple Distribution: 0, Developer ID \
         Application: 1, other: 0\n",
        "ok   simulator runtimes: 1 iOS runtime\n",
    ] {
        assert!(text.contains(line), "{line}in {text}");
    }
}

// --- Xcode ----------------------------------------------------------------------------------

#[test]
fn no_developer_folder_fails_and_holds_back_the_rows_that_need_xcode() {
    let mut machine = Machine::healthy(Os::MacOs);
    let select = machine.apple_tool("xcode-select");
    machine.answer(
        &select,
        &["-p"],
        2,
        "",
        "xcode-select: error: unable to get active developer directory\n",
    );
    let report = machine.report(true);
    assert_fails_with(report.row(Check::Xcode), INSTALL_XCODE);
    assert_eq!(
        found(&report, Check::Xcode),
        "no developer folder is selected"
    );
    for check in [
        Check::XcodeVersion,
        Check::XcodeTools,
        Check::AppleSdks,
        Check::SimulatorRuntimes,
    ] {
        let row = report.row(check);
        assert_eq!(row.level, Level::Warn, "{check:?}");
        assert_eq!(row.found, "not checked: needs Xcode", "{check:?}");
        assert_eq!(row.fix, None, "{check:?}");
    }
    // Neither the Rust targets nor the keychain need Xcode.
    assert_eq!(level(&report, Check::AppleTargets), Level::Ok);
    assert_eq!(level(&report, Check::SigningIdentities), Level::Ok);
    assert!(!ran(&machine, "xcrun"), "xcrun ran without Xcode");
    assert!(!ran(&machine, "xcodebuild"), "xcodebuild ran without Xcode");
}

#[test]
fn only_the_command_line_tools_fail() {
    let mut machine = Machine::healthy(Os::MacOs);
    let select = machine.apple_tool("xcode-select");
    machine
        .fake
        .folder(Path::new("/Library/Developer/CommandLineTools"));
    machine.answer(
        &select,
        &["-p"],
        0,
        "/Library/Developer/CommandLineTools\n",
        "",
    );
    let report = machine.report(true);
    assert_fails_with(report.row(Check::Xcode), INSTALL_XCODE);
    assert_eq!(
        found(&report, Check::Xcode),
        "only the Command Line Tools are selected"
    );
    assert_eq!(level(&report, Check::XcodeTools), Level::Warn);
}

#[test]
fn a_missing_xcode_select_fails() {
    let mut machine = Machine::healthy(Os::MacOs);
    let select = machine.apple_tool("xcode-select");
    machine.fake.remove(&select);
    let report = machine.report(true);
    assert_fails_with(report.row(Check::Xcode), INSTALL_XCODE);
    assert_eq!(found(&report, Check::Xcode), "xcode-select not found");
}

#[test]
fn a_selected_folder_that_is_gone_fails() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.fake.remove(Path::new(XCODE_DEVELOPER));
    let report = machine.report(true);
    assert_fails_with(report.row(Check::Xcode), INSTALL_XCODE);
    assert_eq!(
        found(&report, Check::Xcode),
        "the developer folder xcode-select names does not exist"
    );
}

#[test]
fn an_xcode_select_answer_that_is_no_folder_fails() {
    for answer in ["", "\n", "Developer\n", "relative/Developer\n"] {
        let mut machine = Machine::healthy(Os::MacOs);
        let select = machine.apple_tool("xcode-select");
        machine.answer(&select, &["-p"], 0, answer, "");
        let report = machine.report(true);
        assert_fails_with(report.row(Check::Xcode), INSTALL_XCODE);
        assert_eq!(
            found(&report, Check::Xcode),
            "xcode-select printed no absolute folder",
            "{answer:?}"
        );
    }
}

#[test]
fn developer_dir_replaces_xcode_select() {
    let mut machine = Machine::healthy(Os::MacOs);
    let beta = "/Applications/Xcode-beta.app/Contents/Developer";
    machine
        .fake
        .folder(Path::new(beta))
        .variable("DEVELOPER_DIR", beta);
    // The selected folder is a different one, and xcode-select is never asked.
    let select = machine.apple_tool("xcode-select");
    machine.fake.remove(&select);
    let report = machine.report(true);
    let row = report.row(Check::Xcode);
    assert_eq!(
        (row.level, row.found.as_str()),
        (Level::Ok, "selected with DEVELOPER_DIR")
    );
    assert!(!ran(&machine, "xcode-select"));
}

#[test]
fn a_bad_developer_dir_fails_with_its_own_fix() {
    let fix = "Set DEVELOPER_DIR to the Developer folder inside Xcode \
               (Xcode.app/Contents/Developer), or unset it";
    let cases = [
        (
            "Xcode.app/Contents/Developer",
            "DEVELOPER_DIR is not an absolute path",
        ),
        (
            "/Gone/Xcode.app/Contents/Developer",
            "the folder DEVELOPER_DIR names does not exist",
        ),
    ];
    for (value, wanted) in cases {
        let mut machine = Machine::healthy(Os::MacOs);
        machine.fake.variable("DEVELOPER_DIR", value);
        let report = machine.report(true);
        assert_fails_with(report.row(Check::Xcode), fix);
        assert_eq!(found(&report, Check::Xcode), wanted, "{value}");
    }
}

#[test]
fn developer_dir_with_the_command_line_tools_fails() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine
        .fake
        .folder(Path::new("/Library/Developer/CommandLineTools"));
    machine
        .fake
        .variable("DEVELOPER_DIR", "/Library/Developer/CommandLineTools");
    let report = machine.report(true);
    assert_fails_with(report.row(Check::Xcode), INSTALL_XCODE);
    assert_eq!(
        found(&report, Check::Xcode),
        "only the Command Line Tools are selected"
    );
}

#[test]
fn an_empty_developer_dir_counts_as_unset() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.fake.variable("DEVELOPER_DIR", "");
    let report = machine.report(true);
    assert_eq!(found(&report, Check::Xcode), "selected with xcode-select");
}

#[test]
fn the_xcode_rows_print_no_path() {
    for case in 0..3 {
        let mut machine = Machine::healthy(Os::MacOs);
        let select = machine.apple_tool("xcode-select");
        match case {
            0 => drop(machine.fake.remove(Path::new(XCODE_DEVELOPER))),
            1 => machine.answer(&select, &["-p"], 2, "", &format!("{XCODE_DEVELOPER}\n")),
            _ => drop(
                machine
                    .fake
                    .variable("DEVELOPER_DIR", "/Gone/Xcode.app/Contents/Developer"),
            ),
        }
        let text = machine.report(true).render();
        assert!(!text.contains("/Applications"), "{text}");
        assert!(!text.contains("/Gone"), "{text}");
        assert!(!text.contains("Developer/"), "{text}");
    }
}

// --- Xcode version ----------------------------------------------------------------------------

#[test]
fn the_xcode_version_is_printed_and_any_beta_reads() {
    for (output, wanted) in [
        ("Xcode 26.1\nBuild version 17B55\n", "26.1"),
        ("Xcode 27.0\nBuild version 27A5230g\n", "27.0"),
        ("Xcode 26\n", "26"),
    ] {
        let mut machine = Machine::healthy(Os::MacOs);
        let build = machine.apple_tool("xcodebuild");
        machine.answer(&build, &["-version"], 0, output, "");
        let report = machine.report(true);
        let row = report.row(Check::XcodeVersion);
        assert_eq!(
            (row.level, row.found.as_str()),
            (Level::Ok, wanted),
            "{output}"
        );
    }
}

#[test]
fn an_old_xcode_fails() {
    let mut machine = Machine::healthy(Os::MacOs);
    let build = machine.apple_tool("xcodebuild");
    machine.answer(
        &build,
        &["-version"],
        0,
        "Xcode 15.4\nBuild version 15F31d\n",
        "",
    );
    let report = machine.report(true);
    assert_fails_with(report.row(Check::XcodeVersion), INSTALL_XCODE);
    assert_eq!(
        found(&report, Check::XcodeVersion),
        "15.4; needs 26 or later"
    );
}

#[test]
fn an_xcodebuild_that_fails_or_prints_no_version_fails() {
    let cases = [
        (1, "", "xcodebuild -version failed"),
        (
            0,
            "",
            "xcodebuild -version printed no version this tool reads",
        ),
        (
            0,
            "Xcode\n",
            "xcodebuild -version printed no version this tool reads",
        ),
        (
            0,
            "Xcode beta\n",
            "xcodebuild -version printed no version this tool reads",
        ),
        (
            0,
            "something else 26.1\n",
            "xcodebuild -version printed no version this tool reads",
        ),
    ];
    for (code, output, wanted) in cases {
        let mut machine = Machine::healthy(Os::MacOs);
        let build = machine.apple_tool("xcodebuild");
        machine.answer(&build, &["-version"], code, output, "");
        let report = machine.report(true);
        assert_fails_with(report.row(Check::XcodeVersion), INSTALL_XCODE);
        assert_eq!(found(&report, Check::XcodeVersion), wanted, "{output:?}");
    }
}

#[test]
fn a_missing_xcodebuild_fails() {
    let mut machine = Machine::healthy(Os::MacOs);
    let build = machine.apple_tool("xcodebuild");
    machine.fake.remove(&build);
    let report = machine.report(true);
    assert_fails_with(report.row(Check::XcodeVersion), INSTALL_XCODE);
    assert_eq!(found(&report, Check::XcodeVersion), "xcodebuild not found");
}

// --- Xcode tools and SDKs ------------------------------------------------------------------

#[test]
fn each_missing_xcode_tool_fails_and_is_named() {
    for tool in XCODE_TOOLS {
        let mut machine = Machine::healthy(Os::MacOs);
        let xcrun = machine.apple_tool("xcrun");
        machine.answer(
            &xcrun,
            &["--find", tool],
            1,
            "",
            "xcrun: error: not found\n",
        );
        let report = machine.report(true);
        assert_fails_with(
            report.row(Check::XcodeTools),
            "Run Xcode once to install its components",
        );
        assert_eq!(
            found(&report, Check::XcodeTools),
            format!("missing: {tool}")
        );
    }
}

#[test]
fn several_missing_xcode_tools_are_named_in_order() {
    let mut machine = Machine::healthy(Os::MacOs);
    let xcrun = machine.apple_tool("xcrun");
    machine.answer(&xcrun, &["--find", "lipo"], 1, "", "");
    machine.answer(&xcrun, &["--find", "actool"], 0, "", "");
    let report = machine.report(true);
    assert_eq!(found(&report, Check::XcodeTools), "missing: actool, lipo");
}

#[test]
fn a_missing_xcrun_fails_both_rows_that_use_it() {
    let mut machine = Machine::healthy(Os::MacOs);
    let xcrun = machine.apple_tool("xcrun");
    machine.fake.remove(&xcrun);
    let report = machine.report(true);
    for check in [Check::XcodeTools, Check::AppleSdks] {
        assert_fails_with(report.row(check), INSTALL_XCODE);
        assert_eq!(found(&report, check), "xcrun not found", "{check:?}");
    }
    assert_eq!(level(&report, Check::SimulatorRuntimes), Level::Warn);
}

#[test]
fn a_missing_sdk_fails_with_the_platform_to_add() {
    let cases = [
        ("iphoneos", "Add the iOS platform in Xcode's settings"),
        (
            "iphonesimulator",
            "Add the iOS platform in Xcode's settings",
        ),
        ("macosx", "Add the macOS platform in Xcode's settings"),
    ];
    for (sdk, fix) in cases {
        let mut machine = Machine::healthy(Os::MacOs);
        let xcrun = machine.apple_tool("xcrun");
        machine.answer(&xcrun, &["--sdk", sdk, "--show-sdk-path"], 1, "", "error\n");
        let report = machine.report(true);
        assert_fails_with(report.row(Check::AppleSdks), fix);
        assert_eq!(found(&report, Check::AppleSdks), format!("missing: {sdk}"));
    }
}

#[test]
fn missing_sdks_of_both_platforms_name_both() {
    let mut machine = Machine::healthy(Os::MacOs);
    let xcrun = machine.apple_tool("xcrun");
    for sdk in APPLE_SDKS {
        machine.answer(&xcrun, &["--sdk", sdk, "--show-sdk-path"], 0, "\n", "");
    }
    let report = machine.report(true);
    assert_fails_with(
        report.row(Check::AppleSdks),
        "Add the iOS and macOS platforms in Xcode's settings",
    );
    assert_eq!(
        found(&report, Check::AppleSdks),
        "missing: iphoneos, iphonesimulator, macosx"
    );
}

#[test]
fn the_xcrun_rows_print_no_path() {
    let report = Machine::healthy(Os::MacOs).report(true);
    let text = report.render();
    assert!(!text.contains(".sdk"), "{text}");
    assert!(!text.contains("/usr/bin"), "{text}");
}

// --- Apple targets ------------------------------------------------------------------------------

fn target_add(missing: &[&str]) -> String {
    format!(
        "rustup target add --toolchain 1.100.1 {}",
        missing.join(" ")
    )
}

#[test]
fn missing_apple_targets_fail_with_target_add() {
    let mut machine = Machine::healthy(Os::MacOs);
    let rustup = machine.rustup();
    machine.answer(
        &rustup,
        &TARGET_LIST,
        0,
        "aarch64-linux-android\nx86_64-linux-android\naarch64-apple-darwin\n",
        "",
    );
    let report = machine.report(true);
    let missing = ["aarch64-apple-ios", "aarch64-apple-ios-sim"];
    assert_fails_with(report.row(Check::AppleTargets), &target_add(&missing));
    assert_eq!(
        found(&report, Check::AppleTargets),
        "missing: aarch64-apple-ios, aarch64-apple-ios-sim"
    );
    // The Android row reads the same listing and passes.
    assert_eq!(level(&report, Check::Targets), Level::Ok);
}

#[test]
fn each_apple_target_is_needed() {
    for target in APPLE_TARGETS {
        let mut machine = Machine::healthy(Os::MacOs);
        let rustup = machine.rustup();
        let others: Vec<&str> = APPLE_TARGETS.into_iter().filter(|t| *t != target).collect();
        let listing = format!(
            "aarch64-linux-android\nx86_64-linux-android\n{}\n",
            others.join("\n")
        );
        machine.answer(&rustup, &TARGET_LIST, 0, &listing, "");
        let report = machine.report(true);
        assert_fails_with(report.row(Check::AppleTargets), &target_add(&[target]));
    }
}

#[test]
fn one_target_listing_serves_the_android_and_the_apple_row() {
    let machine = Machine::healthy(Os::MacOs);
    machine.report(true);
    let lists = machine
        .fake
        .invocations()
        .into_iter()
        .filter(|run| run.arguments().first().is_some_and(|word| word == "target"))
        .count();
    assert_eq!(lists, 1);
}

#[test]
fn apple_targets_wait_for_rustup_and_the_toolchain() {
    let mut machine = Machine::healthy(Os::MacOs);
    let rustup = machine.rustup();
    machine.fake.remove(&rustup);
    let report = machine.report(true);
    let row = report.row(Check::AppleTargets);
    assert_eq!(
        (row.level, row.found.as_str()),
        (Level::Warn, "not checked: needs rustup")
    );
    assert_eq!(row.fix, None);

    let mut machine = Machine::healthy(Os::MacOs);
    let rustup = machine.rustup();
    machine.answer(
        &rustup,
        &["toolchain", "list"],
        0,
        "stable-aarch64-apple-darwin\n",
        "",
    );
    let report = machine.report(true);
    assert_eq!(
        found(&report, Check::AppleTargets),
        "not checked: needs the Rust toolchain"
    );
    assert_eq!(level(&report, Check::AppleTargets), Level::Warn);
}

#[test]
fn a_failing_target_listing_is_a_warning_for_both_rows() {
    let mut machine = Machine::healthy(Os::MacOs);
    let rustup = machine.rustup();
    machine.answer(&rustup, &TARGET_LIST, 1, "", "error\n");
    let report = machine.report(true);
    for check in [Check::Targets, Check::AppleTargets] {
        let row = report.row(check);
        assert_eq!(
            (row.level, row.found.as_str()),
            (Level::Warn, "not checked: rustup target list failed"),
            "{check:?}"
        );
    }
}

#[test]
fn an_apps_own_channel_gets_the_apple_fix_without_its_name() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.enter_app();
    machine.add_apple_file("ios,mac");
    machine.fake.file(
        Path::new("/work/hello/rust-toolchain.toml"),
        b"[toolchain]\nchannel = \"1.99.0\"\n",
    );
    let rustup = machine.rustup();
    machine.answer(
        &rustup,
        &["toolchain", "list"],
        0,
        "1.99.0-aarch64-apple-darwin\n",
        "",
    );
    machine.answer(
        &rustup,
        &["target", "list", "--installed", "--toolchain", "1.99.0"],
        0,
        "aarch64-linux-android\nx86_64-linux-android\n",
        "",
    );
    let report = machine.report(true);
    let row = report.row(Check::AppleTargets);
    assert_eq!(row.level, Level::Fail, "{row:?}");
    assert!(
        row.fix
            .as_deref()
            .is_some_and(|fix| !fix.contains("1.99.0")),
        "{row:?}"
    );
    assert!(row.install.is_none(), "{row:?}");
}

// --- Signing identities ---------------------------------------------------------------------

/// One identity line as `security find-identity` prints it.
fn identity(number: u32, hash_digit: char, name: &str) -> String {
    format!(
        "  {number}) {} \"{name}\"\n",
        hash_digit.to_string().repeat(40)
    )
}

fn with_identities(lines: &str) -> Report {
    let mut machine = Machine::healthy(Os::MacOs);
    let security = machine.apple_tool("security");
    let count = lines.lines().count();
    let output = format!("{lines}     {count} valid identities found\n");
    machine.answer(&security, &IDENTITY_ARGUMENTS, 0, &output, "");
    machine.report(true)
}

#[test]
fn identities_are_counted_by_kind() {
    let lines = [
        identity(1, 'A', "Apple Development: Jane Doe (TEAM123456)"),
        identity(2, 'B', "Apple Development: Jane Doe (TEAM654321)"),
        identity(3, 'C', "Apple Distribution: Jane Doe (TEAM123456)"),
        identity(
            4,
            'D',
            "Developer ID Application: Doe Software Ltd (TEAM123456)",
        ),
        identity(5, 'E', "Mac Developer: Jane Doe (TEAM123456)"),
    ]
    .concat();
    let report = with_identities(&lines);
    let row = report.row(Check::SigningIdentities);
    assert_eq!(row.level, Level::Ok);
    assert_eq!(
        row.found,
        "Apple Development: 2, Apple Distribution: 1, Developer ID Application: 1, other: 1"
    );
}

#[test]
fn the_identity_row_prints_no_name_hash_or_team_id() {
    let lines = [
        identity(1, 'A', "Apple Development: Jane Doe (TEAM123456)"),
        identity(
            2,
            'B',
            "Developer ID Application: Doe Software Ltd (TEAM123456)",
        ),
        identity(3, 'C', "Jane's Self Signed Cert"),
        identity(4, 'D', "Mac Developer: Jane Doe (TEAM123456)"),
        identity(5, 'E', "Company Code Signing: Doe (TEAM123456)"),
    ]
    .concat();
    let report = with_identities(&lines);
    let text = report.render();
    for secret in [
        "Jane",
        "Doe",
        "TEAM123456",
        "Self Signed",
        "Software",
        "Company",
        "Code Signing",
        "Mac Developer",
        &"A".repeat(40),
        &"C".repeat(40),
        &"E".repeat(8),
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    // A kind the tool does not list is counted, never named.
    assert!(text.contains("other: 3"), "{text}");
}

#[test]
fn the_fixture_identities_never_reach_the_report() {
    // The healthy Mac's own fixture holds a name, a hash and a team id.
    let text = Machine::healthy(Os::MacOs).report(true).render();
    for secret in ["Jane", "Doe", "TEAM123456", "0A1B2C3D", "FEDCBA98"] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    assert!(IDENTITIES.contains("Jane Doe"), "the fixture holds a name");
}

#[test]
fn a_line_that_is_no_identity_is_not_counted() {
    let hash = "A".repeat(40);
    let output = format!(
        "Policy: Code Signing\n  Matching identities\n  1) nothashx \"Apple Development: X\"\n  \
         x) {hash} \"Apple Development: X\"\n  ) {hash} \"Apple Development: X\"\n  \
         2) {hash} Apple Development: X\n     0 valid identities found\n"
    );
    let mut machine = Machine::healthy(Os::MacOs);
    let security = machine.apple_tool("security");
    machine.answer(&security, &IDENTITY_ARGUMENTS, 0, &output, "");
    let report = machine.report(true);
    assert_eq!(level(&report, Check::SigningIdentities), Level::Warn);
}

#[test]
fn no_identity_is_a_warning_with_the_sign_in_line() {
    let report = with_identities("");
    let row = report.row(Check::SigningIdentities);
    assert_eq!(row.level, Level::Warn);
    assert_eq!(
        row.found,
        "Apple Development: 0, Apple Distribution: 0, Developer ID Application: 0, other: 0 \
         (ad-hoc builds work; a device or a store build needs one)"
    );
    assert_eq!(
        row.fix.as_deref(),
        Some("Sign in with your Apple ID in Xcode's Accounts settings")
    );
    assert!(report.verdict().is_ok(), "a warning does not fail the run");
    assert!(
        report
            .render()
            .contains("     fix: Sign in with your Apple ID")
    );
}

#[test]
fn a_failing_or_missing_security_is_a_warning() {
    let mut machine = Machine::healthy(Os::MacOs);
    let security = machine.apple_tool("security");
    machine.answer(&security, &IDENTITY_ARGUMENTS, 44, "", "error\n");
    let report = machine.report(true);
    let row = report.row(Check::SigningIdentities);
    assert_eq!(
        (row.level, row.found.as_str()),
        (Level::Warn, "not checked: security find-identity failed")
    );

    machine.fake.remove(&security);
    let report = machine.report(true);
    let row = report.row(Check::SigningIdentities);
    assert_eq!(
        (row.level, row.found.as_str()),
        (Level::Warn, "not checked: security is not on PATH")
    );
}

#[test]
fn a_failing_security_leaks_nothing_on_either_stream() {
    let listing = format!(
        "  1) {} \"Apple Development: Jane Doe (TEAM123456)\"\n",
        "A".repeat(40)
    );
    let mut machine = Machine::healthy(Os::MacOs);
    let security = machine.apple_tool("security");
    // The tool fails, with the identity on standard output and on standard error.
    machine.answer(&security, &IDENTITY_ARGUMENTS, 44, &listing, &listing);
    let text = machine.report(true).render();
    assert!(
        text.contains("warn signing identities: not checked: security find-identity failed\n"),
        "{text}"
    );
    for secret in [
        "Jane",
        "Doe",
        "TEAM123456",
        "AAAAAAAA",
        "Apple Development: J",
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
}

#[test]
fn the_identity_listing_asks_for_valid_code_signing_identities_only() {
    let machine = Machine::healthy(Os::MacOs);
    machine.report(true);
    let asked: Vec<Vec<String>> = machine
        .fake
        .invocations()
        .into_iter()
        .filter(|run| {
            run.program()
                .file_name()
                .is_some_and(|name| name == "security")
        })
        .map(|run| {
            run.arguments()
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect()
        })
        .collect();
    assert_eq!(asked, [IDENTITY_ARGUMENTS.map(str::to_owned).to_vec()]);
}

// --- Simulator runtimes ---------------------------------------------------------------------

fn with_runtimes(output: &str, code: i32) -> Report {
    let mut machine = Machine::healthy(Os::MacOs);
    let xcrun = machine.apple_tool("xcrun");
    machine.answer(&xcrun, &["simctl", "list", "runtimes"], code, output, "");
    machine.report(true)
}

#[test]
fn no_runtime_is_a_warning_with_its_fix() {
    let report = with_runtimes("== Runtimes ==\n", 0);
    let row = report.row(Check::SimulatorRuntimes);
    assert_eq!(row.level, Level::Warn);
    assert_eq!(
        row.found,
        "none installed (only framebind run ios-sim needs one)"
    );
    assert_eq!(
        row.fix.as_deref(),
        Some("Add an iOS Simulator runtime in Xcode's settings")
    );
    assert!(report.verdict().is_ok());
}

#[test]
fn runtimes_are_counted_and_an_unavailable_one_is_not() {
    let output = "== Runtimes ==\n\
        iOS 26.1 (26.1 - 23B80) - com.apple.CoreSimulator.SimRuntime.iOS-26-1\n\
        iOS 18.2 (18.2 - 22C150) - com.apple.CoreSimulator.SimRuntime.iOS-18-2\n\
        iOS 16.0 (16.0 - 20A360) - com.apple.CoreSimulator.SimRuntime.iOS-16-0 (unavailable, not supported)\n\
        watchOS 11.0 (11.0 - 22R349) - com.apple.CoreSimulator.SimRuntime.watchOS-11-0\n";
    let report = with_runtimes(output, 0);
    let row = report.row(Check::SimulatorRuntimes);
    assert_eq!(
        (row.level, row.found.as_str()),
        (Level::Ok, "2 iOS runtimes")
    );
}

#[test]
fn only_an_unavailable_runtime_reads_as_none() {
    let output = "iOS 16.0 (16.0 - 20A360) - x (unavailable, gone)\n";
    let report = with_runtimes(output, 0);
    assert_eq!(level(&report, Check::SimulatorRuntimes), Level::Warn);
}

#[test]
fn a_failing_runtime_listing_is_not_checked() {
    let report = with_runtimes("", 1);
    let row = report.row(Check::SimulatorRuntimes);
    assert_eq!(
        (row.level, row.found.as_str()),
        (
            Level::Warn,
            "not checked: xcrun simctl list runtimes failed"
        )
    );
    assert_eq!(row.fix, None);
}

#[test]
fn the_fixture_runtime_is_the_one_the_healthy_mac_holds() {
    assert!(RUNTIMES.contains("iOS 26.1"));
}

// --- The tools run, and how ------------------------------------------------------------------

#[test]
fn the_apple_probes_run_captured_and_never_change_the_machine() {
    let machine = Machine::healthy(Os::MacOs);
    machine.report(true);
    let runs = machine.fake.recorded();
    for name in ["xcode-select", "xcodebuild", "xcrun", "security"] {
        let own: Vec<_> = runs
            .iter()
            .filter(|(_, run)| run.program().file_name().is_some_and(|file| file == name))
            .collect();
        assert!(!own.is_empty(), "{name} never ran");
        for (mode, run) in own {
            assert_eq!(*mode, RunMode::Captured, "{name}");
            // Read-only: never `xcode-select -s`, `xcodebuild -license` or an install.
            let words: Vec<String> = run
                .arguments()
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect();
            let allowed = matches!(
                (name, words.first().map(String::as_str)),
                ("xcode-select", Some("-p"))
                    | ("xcodebuild", Some("-version"))
                    | ("xcrun", Some("--find" | "--sdk" | "simctl"))
                    | ("security", Some("find-identity"))
            );
            assert!(allowed, "{name} {words:?}");
        }
    }
}
