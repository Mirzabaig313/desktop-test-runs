//! The Apple rows of `framebind doctor`: Xcode, its tools and SDKs, the Rust targets, the signing
//! identities and the simulator runtimes.
//!
//! The probes only read. No path is printed. An identity's name holds the developer's own name, so
//! its row prints counts only. While the Xcode row fails, the rows that need Xcode are warnings.

use std::path::Path;

use super::checks::{Channel, InstalledTargets, Machine, is_folder, names_list, targets_row};
use super::{Check, Level, Row, hints};
use crate::project::version::is_version;
use crate::system::Os;
use crate::tools;

/// The oldest Xcode App Store Connect takes. Not verified.
const MIN_XCODE_MAJOR: u32 = 26;

/// Asked for with `xcrun --find`.
const XCODE_TOOLS: [&str; 4] = ["swiftc", "actool", "codesign", "lipo"];

/// The names `xcrun --sdk` takes.
const IOS_SDKS: [&str; 2] = ["iphoneos", "iphonesimulator"];
const MAC_SDKS: [&str; 1] = ["macosx"];

/// Kinds that are counted by name. All others count as "other".
const IDENTITY_KINDS: [&str; 3] = [
    "Apple Development",
    "Apple Distribution",
    "Developer ID Application",
];

/// The folder of the Command Line Tools, which have no `actool` and no iPhone SDK.
const COMMAND_LINE_TOOLS: &str = "CommandLineTools";

const NEEDS_XCODE: &str = "not checked: needs Xcode";

/// In the report's order.
const APPLE_CHECKS: [Check; 7] = [
    Check::Xcode,
    Check::XcodeVersion,
    Check::XcodeTools,
    Check::AppleSdks,
    Check::AppleTargets,
    Check::SigningIdentities,
    Check::SimulatorRuntimes,
];

pub(super) fn rows(
    machine: &Machine<'_>,
    channel: &Channel,
    installed_targets: &InstalledTargets,
) -> Vec<Row> {
    if machine.os == Os::MacOs && !machine.apple() {
        return APPLE_CHECKS
            .map(|check| Row::not_in_platforms(check, "ios or mac"))
            .into();
    }
    if machine.os != Os::MacOs {
        return APPLE_CHECKS.map(Row::not_applicable).into();
    }
    let xcode = xcode_row(machine);
    let has_xcode = xcode.level == Level::Ok;
    let needing_xcode = |check: Check, row: fn(&Machine<'_>) -> Row| {
        if has_xcode {
            row(machine)
        } else {
            Row::warn(check, NEEDS_XCODE)
        }
    };
    vec![
        xcode,
        needing_xcode(Check::XcodeVersion, version_row),
        needing_xcode(Check::XcodeTools, tools_row),
        needing_xcode(Check::AppleSdks, sdks_row),
        targets_row(
            machine,
            Check::AppleTargets,
            channel,
            installed_targets,
            &machine.apple_targets(),
        ),
        identities_row(machine),
        if machine.ios() {
            needing_xcode(Check::SimulatorRuntimes, runtimes_row)
        } else {
            Row::not_in_platforms(Check::SimulatorRuntimes, "ios")
        },
    ]
}

/// Where the developer folder comes from.
#[derive(Clone, Copy)]
enum Named {
    DeveloperDir,
    XcodeSelect,
}

impl Named {
    const fn setting(self) -> &'static str {
        match self {
            Self::DeveloperDir => "DEVELOPER_DIR",
            Self::XcodeSelect => "xcode-select",
        }
    }
}

/// Checks the folder `DEVELOPER_DIR` names, else the one `xcode-select -p` prints.
fn xcode_row(machine: &Machine<'_>) -> Row {
    let from_variable = machine
        .system
        .var("DEVELOPER_DIR")
        .filter(|value| !value.is_empty());
    let (folder, named) = match from_variable {
        Some(value) => (value.to_string_lossy().into_owned(), Named::DeveloperDir),
        None => match selected_folder(machine) {
            Ok(folder) => (folder, Named::XcodeSelect),
            Err(found) => return Row::fail(Check::Xcode, found, hints::xcode()),
        },
    };
    let fix = match named {
        Named::DeveloperDir => hints::developer_dir(),
        Named::XcodeSelect => hints::xcode(),
    };
    let setting = named.setting();
    let path = Path::new(&folder);
    if !tools::is_absolute_entry(machine.os, &folder) {
        let found = match named {
            Named::DeveloperDir => "DEVELOPER_DIR is not an absolute path".to_owned(),
            Named::XcodeSelect => "xcode-select printed no absolute folder".to_owned(),
        };
        return Row::fail(Check::Xcode, found, fix);
    }
    if !is_folder(machine.system, path) {
        let found = match named {
            Named::DeveloperDir => "the folder DEVELOPER_DIR names does not exist".to_owned(),
            Named::XcodeSelect => {
                "the developer folder xcode-select names does not exist".to_owned()
            }
        };
        return Row::fail(Check::Xcode, found, fix);
    }
    if path
        .file_name()
        .is_some_and(|name| name == COMMAND_LINE_TOOLS)
    {
        return Row::fail(
            Check::Xcode,
            "only the Command Line Tools are selected",
            hints::xcode(),
        );
    }
    Row::ok(Check::Xcode, format!("selected with {setting}"))
}

/// The folder `xcode-select -p` prints. The error is the row's text.
fn selected_folder(machine: &Machine<'_>) -> Result<String, &'static str> {
    let select = tools::xcode_select(machine.system).ok_or("xcode-select not found")?;
    let captured = machine
        .tool(&select, &["-p"])
        .filter(|captured| captured.status.succeeded())
        .ok_or("no developer folder is selected")?;
    let first = captured.output_lines().into_iter().next();
    let first = first.map(|line| line.trim().to_owned()).unwrap_or_default();
    if first.is_empty() {
        return Err("xcode-select printed no absolute folder");
    }
    Ok(first)
}

fn version_row(machine: &Machine<'_>) -> Row {
    let fail = |found: String| Row::fail(Check::XcodeVersion, found, hints::xcode());
    let Some(xcodebuild) = tools::xcodebuild(machine.system) else {
        return fail("xcodebuild not found".to_owned());
    };
    let Some(captured) = machine
        .tool(&xcodebuild, &["-version"])
        .filter(|captured| captured.status.succeeded())
    else {
        return fail("xcodebuild -version failed".to_owned());
    };
    let lines = captured.output_lines();
    let version = lines.iter().find_map(|line| xcode_version(line));
    match version {
        Some((version, major)) if major >= MIN_XCODE_MAJOR => Row::ok(Check::XcodeVersion, version),
        Some((version, _)) => fail(format!("{version}; needs {MIN_XCODE_MAJOR} or later")),
        None => fail("xcodebuild -version printed no version this tool reads".to_owned()),
    }
}

/// `Xcode 26.1` is `("26.1", 26)`.
fn xcode_version(line: &str) -> Option<(&str, u32)> {
    let version = line.strip_prefix("Xcode ")?.split_whitespace().next()?;
    if !is_version(version) {
        return None;
    }
    let digits: String = version.chars().take_while(char::is_ascii_digit).collect();
    Some((version, digits.parse().ok()?))
}

fn tools_row(machine: &Machine<'_>) -> Row {
    let Some(xcrun) = tools::xcrun(machine.system) else {
        return Row::fail(Check::XcodeTools, "xcrun not found", hints::xcode());
    };
    let missing: Vec<&str> = XCODE_TOOLS
        .into_iter()
        .filter(|tool| !prints_a_line(machine, &xcrun, &["--find", tool]))
        .collect();
    if missing.is_empty() {
        return Row::ok(Check::XcodeTools, names_list(&XCODE_TOOLS));
    }
    Row::fail(
        Check::XcodeTools,
        format!("missing: {}", missing.join(", ")),
        hints::xcode_components(),
    )
}

/// The SDKs for the app's platforms, or all of them outside an app.
fn needed_sdks(machine: &Machine<'_>) -> Vec<&'static str> {
    let mut sdks = Vec::new();
    if machine.ios() {
        sdks.extend(IOS_SDKS);
    }
    if machine.mac() {
        sdks.extend(MAC_SDKS);
    }
    sdks
}

fn sdks_row(machine: &Machine<'_>) -> Row {
    let Some(xcrun) = tools::xcrun(machine.system) else {
        return Row::fail(Check::AppleSdks, "xcrun not found", hints::xcode());
    };
    let needed = needed_sdks(machine);
    let missing: Vec<&str> = needed
        .iter()
        .copied()
        .filter(|sdk| !prints_a_line(machine, &xcrun, &["--sdk", sdk, "--show-sdk-path"]))
        .collect();
    if missing.is_empty() {
        return Row::ok(Check::AppleSdks, names_list(&needed));
    }
    Row::fail(
        Check::AppleSdks,
        format!("missing: {}", missing.join(", ")),
        hints::apple_platforms(&missing),
    )
}

/// Whether `xcrun` succeeds and prints something.
fn prints_a_line(machine: &Machine<'_>, xcrun: &Path, arguments: &[&str]) -> bool {
    machine
        .tool(xcrun, arguments)
        .filter(|captured| captured.status.succeeded())
        .is_some_and(|captured| {
            captured
                .output_lines()
                .iter()
                .any(|line| !line.trim().is_empty())
        })
}

#[derive(Default)]
struct IdentityCounts {
    named: [usize; IDENTITY_KINDS.len()],
    other: usize,
}

impl IdentityCounts {
    fn total(&self) -> usize {
        self.named.iter().sum::<usize>() + self.other
    }

    /// The count of each kind, and of the rest.
    fn text(&self) -> String {
        let mut parts: Vec<String> = IDENTITY_KINDS
            .iter()
            .zip(self.named)
            .map(|(kind, count)| format!("{kind}: {count}"))
            .collect();
        parts.push(format!("other: {}", self.other));
        parts.join(", ")
    }
}

fn identities_row(machine: &Machine<'_>) -> Row {
    let not_checked =
        |why: &str| Row::warn(Check::SigningIdentities, format!("not checked: {why}"));
    let Some(security) = tools::security(machine.system) else {
        return not_checked("security is not on PATH");
    };
    let arguments = ["find-identity", "-v", "-p", "codesigning"];
    let Some(captured) = machine
        .tool(&security, &arguments)
        .filter(|captured| captured.status.succeeded())
    else {
        return not_checked("security find-identity failed");
    };
    let mut counts = IdentityCounts::default();
    for line in captured.output_lines() {
        match identity_kind(&line) {
            Some(Some(kind)) => counts.named[kind] += 1,
            Some(None) => counts.other += 1,
            None => {}
        }
    }
    if counts.total() > 0 {
        return Row::ok(Check::SigningIdentities, counts.text());
    }
    Row::warn_with_fix(
        Check::SigningIdentities,
        format!(
            "{} (ad-hoc builds work; a device or a store build needs one)",
            counts.text()
        ),
        hints::signing_identity(),
    )
}

/// The kind of the identity in a line such as `  1) <hash> "<name>"`, as an index into
/// [`IDENTITY_KINDS`]. `Some(None)` is an identity of another kind.
fn identity_kind(line: &str) -> Option<Option<usize>> {
    let (number, rest) = line.trim_start().split_once(')')?;
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let (hash, quoted) = rest.trim_start().split_once(' ')?;
    if hash.len() < 8 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let name = quoted.trim().strip_prefix('"')?.strip_suffix('"')?;
    let kind = IDENTITY_KINDS.iter().position(|kind| {
        name.strip_prefix(kind)
            .is_some_and(|after| after.starts_with(':'))
    });
    Some(kind)
}

fn runtimes_row(machine: &Machine<'_>) -> Row {
    let Some(xcrun) = tools::xcrun(machine.system) else {
        return Row::warn(
            Check::SimulatorRuntimes,
            "not checked: xcrun is not on PATH",
        );
    };
    let Some(captured) = machine
        .tool(&xcrun, &["simctl", "list", "runtimes"])
        .filter(|captured| captured.status.succeeded())
    else {
        return Row::warn(
            Check::SimulatorRuntimes,
            "not checked: xcrun simctl list runtimes failed",
        );
    };
    let count = captured
        .output_lines()
        .iter()
        .filter(|line| line.starts_with("iOS ") && !line.contains("(unavailable"))
        .count();
    match count {
        0 => Row::warn_with_fix(
            Check::SimulatorRuntimes,
            "none installed (only framebind run ios-sim needs one)",
            hints::simulator_runtime(),
        ),
        1 => Row::ok(Check::SimulatorRuntimes, "1 iOS runtime"),
        count => Row::ok(Check::SimulatorRuntimes, format!("{count} iOS runtimes")),
    }
}
