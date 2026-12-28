//! The privacy manifest of an iPhone bundle, checked against Apple's list of APIs that need a
//! reason. Macs are not on that list.
//!
//! The executable's undefined symbols (`nm -u`) and strings (`strings -a`, which also shows
//! Objective-C selectors) are compared with the list. A name that is only looked up with `dlsym` is
//! not seen. `scripts/build-apple.sh` has the same lists.

use std::collections::BTreeSet;
use std::path::Path;

use super::fstat::{self, FstatVerdict};
use super::steps::Build;
use crate::exit::Failure;

/// Starts every category in a manifest.
const CATEGORY_PREFIX: &str = "NSPrivacyAccessedAPICategory";

/// Where an API can be seen in an executable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Where {
    /// In `nm -u`.
    Symbol,
    /// In `strings -a`.
    Text,
}

/// An API and the categories of which one must be declared.
pub(super) struct RequiredApi {
    pub(super) shows_in: Where,
    pub(super) name: &'static str,
    pub(super) categories: &'static [&'static str],
}

const fn api(
    shows_in: Where,
    name: &'static str,
    categories: &'static [&'static str],
) -> RequiredApi {
    RequiredApi {
        shows_in,
        name,
        categories,
    }
}

const FILE_TIMESTAMP: &[&str] = &["FileTimestamp"];
const FILE_AND_DISK: &[&str] = &["FileTimestamp", "DiskSpace"];
const BOOT_TIME: &[&str] = &["SystemBootTime"];
const DISK_SPACE: &[&str] = &["DiskSpace"];
const KEYBOARDS: &[&str] = &["ActiveKeyboards"];
const DEFAULTS: &[&str] = &["UserDefaults"];

/// The APIs under `NSPrivacyAccessedAPIType` on developer.apple.com.
pub(super) const REQUIRED_APIS: [RequiredApi; 28] = [
    api(Where::Symbol, "_stat", FILE_TIMESTAMP),
    api(Where::Symbol, "_fstat", FILE_TIMESTAMP),
    api(Where::Symbol, "_fstatat", FILE_TIMESTAMP),
    api(Where::Symbol, "_lstat", FILE_TIMESTAMP),
    api(Where::Symbol, "_getattrlist", FILE_AND_DISK),
    api(Where::Symbol, "_fgetattrlist", FILE_AND_DISK),
    api(Where::Symbol, "_getattrlistat", FILE_AND_DISK),
    api(Where::Symbol, "_getattrlistbulk", FILE_TIMESTAMP),
    api(Where::Symbol, "_NSFileCreationDate", FILE_TIMESTAMP),
    api(Where::Symbol, "_NSFileModificationDate", FILE_TIMESTAMP),
    api(
        Where::Symbol,
        "_NSURLContentModificationDateKey",
        FILE_TIMESTAMP,
    ),
    api(Where::Symbol, "_NSURLCreationDateKey", FILE_TIMESTAMP),
    api(Where::Text, "fileModificationDate", FILE_TIMESTAMP),
    api(Where::Symbol, "_mach_absolute_time", BOOT_TIME),
    api(Where::Text, "systemUptime", BOOT_TIME),
    api(Where::Symbol, "_statfs", DISK_SPACE),
    api(Where::Symbol, "_statvfs", DISK_SPACE),
    api(Where::Symbol, "_fstatfs", DISK_SPACE),
    api(Where::Symbol, "_fstatvfs", DISK_SPACE),
    api(
        Where::Symbol,
        "_NSURLVolumeAvailableCapacityKey",
        DISK_SPACE,
    ),
    api(
        Where::Symbol,
        "_NSURLVolumeAvailableCapacityForImportantUsageKey",
        DISK_SPACE,
    ),
    api(
        Where::Symbol,
        "_NSURLVolumeAvailableCapacityForOpportunisticUsageKey",
        DISK_SPACE,
    ),
    api(Where::Symbol, "_NSURLVolumeTotalCapacityKey", DISK_SPACE),
    api(Where::Symbol, "_NSFileSystemFreeSize", DISK_SPACE),
    api(Where::Symbol, "_NSFileSystemSize", DISK_SPACE),
    api(Where::Text, "activeInputModes", KEYBOARDS),
    api(Where::Symbol, "_OBJC_CLASS_$_NSUserDefaults", DEFAULTS),
    api(Where::Text, "NSUserDefaults", DEFAULTS),
];

/// The reasons Apple allows for each category.
pub(super) const REASON_CODES: [(&str, &[&str]); 5] = [
    ("FileTimestamp", &["DDA9.1", "C617.1", "3B52.1", "0A2A.1"]),
    ("SystemBootTime", &["35F9.1", "8FFB.1", "3D61.1"]),
    ("DiskSpace", &["85F4.1", "E174.1", "7D9E.1", "B728.1"]),
    ("ActiveKeyboards", &["3EC4.1", "54BD.1"]),
    ("UserDefaults", &["CA92.1", "1C8F.1", "C56D.1", "AC6B.1"]),
];

/// The API whose callers are checked too ([`fstat`]).
const FSTAT: &str = "_fstat";

/// Printed when only accepted callers use `_fstat` and it is not declared.
const KEPT_FSTAT_LINE: &str = "kept undeclared: _fstat (no reason of Apple's list fits the two \
                               version lookups, and its callers stay linked)";

/// Ends the refusal of an API that is not declared.
const DECLARE_IT: &str = "Declare the category in apple/App/PrivacyInfo.xcprivacy with a reason of \
                          Apple's list that fits what the app does";

/// Follows [`DECLARE_IT`] for an API of the file timestamps.
const TIMESTAMP_REASON: &str = ": for NSPrivacyAccessedAPICategoryFileTimestamp, C617.1 is the one \
                                for files inside the app's own container. Check that it fits";

/// The categories the manifest declares with a reason. A category or a reason that is not on
/// Apple's list is an error.
pub(super) fn declared_categories(
    build: &Build<'_>,
    manifest: &Path,
) -> Result<BTreeSet<String>, Failure> {
    let mut declared = BTreeSet::new();
    for index in 0_usize.. {
        let entry = format!("NSPrivacyAccessedAPITypes.{index}");
        if !build.plutil_extract_ok(&entry, "xml1", manifest) {
            return Ok(declared);
        }
        let category = build
            .plutil_extract_text(&format!("{entry}.NSPrivacyAccessedAPIType"), manifest)
            .unwrap_or_default();
        let name = category.strip_prefix(CATEGORY_PREFIX).unwrap_or_default();
        let Some((_, codes)) = REASON_CODES.iter().find(|(known, _)| *known == name) else {
            return Err(Failure::step_failed(
                "PrivacyInfo.xcprivacy holds an entry that is not a category of Apple's list",
            ));
        };
        let mut reasons = 0_usize;
        while let Some(reason) = build.plutil_extract_text(
            &format!("{entry}.NSPrivacyAccessedAPITypeReasons.{reasons}"),
            manifest,
        ) {
            if !codes.contains(&reason.as_str()) {
                return Err(Failure::step_failed(format!(
                    "PrivacyInfo.xcprivacy holds a reason that Apple's list does not give for \
                     {name}"
                )));
            }
            reasons += 1;
        }
        if reasons > 0 {
            declared.insert(name.to_owned());
        }
    }
    Ok(declared)
}

/// The APIs of [`REQUIRED_APIS`] that one table of the executable names. Every app has symbols and
/// strings, so an empty table means the tool read nothing.
fn read_table(
    build: &Build<'_>,
    label: &str,
    executable: &Path,
    shows_in: Where,
) -> Result<BTreeSet<&'static str>, Failure> {
    let (program, flag) = match shows_in {
        Where::Symbol => ("nm", "-u"),
        Where::Text => ("strings", "-a"),
    };
    let invocation = build.tool_invocation(program).arg(flag).arg(executable);
    let mut is_empty = true;
    let mut found = BTreeSet::new();
    let captured = build.lines(label, invocation, &mut |line| {
        is_empty = false;
        if let Some(entry) = REQUIRED_APIS
            .iter()
            .find(|entry| entry.shows_in == shows_in && entry.name == line)
        {
            found.insert(entry.name);
        }
    })?;
    if is_empty {
        build.keep_log(label, &captured);
        return Err(Failure::step_failed(format!(
            "{program} printed nothing for the executable; its output is in {}/{label}.log",
            build.rel_out
        )));
    }
    Ok(found)
}

/// Checks that a category of every API of the list in the executable is declared. `_fstat` may stay
/// undeclared when only accepted callers use it.
pub(super) fn check_required_reasons(
    build: &Build<'_>,
    executable: &Path,
    declared: &BTreeSet<String>,
) -> Result<(), Failure> {
    let symbols = read_table(build, "nm-undefined", executable, Where::Symbol)?;
    let texts = read_table(build, "strings", executable, Where::Text)?;
    let mut missing = Vec::new();
    let mut needs_timestamp = false;
    for entry in &REQUIRED_APIS {
        let names = match entry.shows_in {
            Where::Symbol => &symbols,
            Where::Text => &texts,
        };
        if !names.contains(entry.name) {
            continue;
        }
        let is_declared = |category: &&str| declared.contains(*category);
        if entry.categories.iter().any(is_declared) {
            continue;
        }
        if entry.name == FSTAT && fstat::known_callers(build, executable)? == FstatVerdict::Known {
            build.console_line(KEPT_FSTAT_LINE)?;
            continue;
        }
        needs_timestamp |= entry.categories.contains(&"FileTimestamp");
        missing.push(format!(
            "{} needs {}",
            entry.name,
            categories_text(entry.categories)
        ));
    }
    if missing.is_empty() {
        return Ok(());
    }
    Err(Failure::step_failed(format!(
        "PrivacyInfo.xcprivacy: {}. {DECLARE_IT}{}",
        missing.join(", "),
        if needs_timestamp {
            TIMESTAMP_REASON
        } else {
            ""
        }
    )))
}

fn categories_text(categories: &[&str]) -> String {
    categories
        .iter()
        .map(|category| format!("{CATEGORY_PREFIX}{category}"))
        .collect::<Vec<_>>()
        .join(" or ")
}
