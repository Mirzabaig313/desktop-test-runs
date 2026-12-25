//! The privacy manifest of an iPhone bundle: Apple's required-reason list, the reasons it gives
//! for each category, and the check of an executable against the categories the manifest
//! declares. Macs are not in Apple's list, so a Mac build copies no manifest and runs none of
//! this.
//!
//! The lists are `scripts/build-apple.sh`'s `required_reason_apis` and `required_reason_codes`
//! (a test compares the two). The executable is read whole, as lines of `nm -u` and `strings -a`
//! (`strings` finds an Objective-C selector `nm` does not list), and a name matches as a whole
//! line. A name reached only through `dlsym` is not seen.

use std::collections::BTreeSet;
use std::path::Path;

use super::fstat::{self, FstatVerdict};
use super::steps::Build;
use crate::exit::Failure;
use crate::system::ErrorTo;

/// The prefix of every category name in a manifest.
const CATEGORY_PREFIX: &str = "NSPrivacyAccessedAPICategory";

/// Where an API shows in a linked executable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Where {
    /// A line of `nm -u`.
    Symbol,
    /// A line of `strings -a`.
    Text,
}

/// One API of Apple's list: where it shows, its name and the categories it needs.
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

/// The APIs of Apple's required-reason list (developer.apple.com, `NSPrivacyAccessedAPIType`,
/// read 2026-12-16).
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

/// The reasons Apple's page gives for each category.
pub(super) const REASON_CODES: [(&str, &[&str]); 5] = [
    ("FileTimestamp", &["DDA9.1", "C617.1", "3B52.1", "0A2A.1"]),
    ("SystemBootTime", &["35F9.1", "8FFB.1", "3D61.1"]),
    ("DiskSpace", &["85F4.1", "E174.1", "7D9E.1", "B728.1"]),
    ("ActiveKeyboards", &["3EC4.1", "54BD.1"]),
    ("UserDefaults", &["CA92.1", "1C8F.1", "C56D.1", "AC6B.1"]),
];

/// The one API whose caller list the check reads (`fstat`).
const FSTAT: &str = "_fstat";

/// The line printed when the callers of `_fstat` are all ones no reason of Apple's list fits
/// and that stay linked whatever the app does.
const KEPT_FSTAT_LINE: &str = "kept undeclared: _fstat (no reason of Apple's list fits the two \
                               version lookups, and its callers stay linked)";

/// The categories a manifest declares with at least one reason, read with `plutil` entry by
/// entry. A category, or a reason of one, that Apple's list does not hold is a failed check.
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

/// What the lines of `nm -u` and `strings -a` of an executable showed of the required-reason
/// list: which names were present, and whether each table held any line.
struct Seen {
    symbols: BTreeSet<&'static str>,
    texts: BTreeSet<&'static str>,
    symbol_lines: usize,
    text_lines: usize,
}

/// Reads one table of `executable` (`nm -u` or `strings -a`) into `seen`. A table with no line
/// is a tool that read nothing: every app imports symbols and holds strings.
fn read_table(
    build: &Build<'_>,
    label: &str,
    executable: &Path,
    shows_in: Where,
    slice: Option<&str>,
    seen: &mut Seen,
) -> Result<(), Failure> {
    let (program, flag) = match shows_in {
        Where::Symbol => ("nm", "-u"),
        Where::Text => ("strings", "-a"),
    };
    let mut invocation = build.tool_invocation(program);
    if let Some(slice) = slice {
        invocation = invocation.args(["-arch", slice]);
    }
    let invocation = invocation.arg(flag).arg(executable);
    let mut count = 0_usize;
    let mut found = BTreeSet::new();
    let captured = build.lines(label, invocation, ErrorTo::Kept, &mut |line| {
        count += 1;
        if let Some(entry) = REQUIRED_APIS
            .iter()
            .find(|entry| entry.shows_in == shows_in && entry.name == line)
        {
            found.insert(entry.name);
        }
    })?;
    if count == 0 {
        build.keep_log(label, &captured);
        return Err(Failure::step_failed(format!(
            "{program} printed nothing for the executable; its output is in {}/{label}.log",
            build.rel_out
        )));
    }
    match shows_in {
        Where::Symbol => {
            seen.symbols = found;
            seen.symbol_lines = count;
        }
        Where::Text => {
            seen.texts = found;
            seen.text_lines = count;
        }
    }
    Ok(())
}

/// Checks the executable against the declared categories before it is signed: every
/// required-reason API it names is in a category the manifest declares with a reason, except
/// `_fstat` from the callers [`fstat::known_callers`] accepts. One failure names each API that
/// is not covered. `slice` is the architecture of a universal executable.
pub(super) fn check_required_reasons(
    build: &Build<'_>,
    executable: &Path,
    declared: &BTreeSet<String>,
    slice: Option<&str>,
) -> Result<(), Failure> {
    let suffix = slice.map(|slice| format!("-{slice}")).unwrap_or_default();
    let mut seen = Seen {
        symbols: BTreeSet::new(),
        texts: BTreeSet::new(),
        symbol_lines: 0,
        text_lines: 0,
    };
    read_table(
        build,
        &format!("nm-undefined{suffix}"),
        executable,
        Where::Symbol,
        slice,
        &mut seen,
    )?;
    read_table(
        build,
        &format!("strings{suffix}"),
        executable,
        Where::Text,
        slice,
        &mut seen,
    )?;
    let mut missing = Vec::new();
    for entry in &REQUIRED_APIS {
        let names = match entry.shows_in {
            Where::Symbol => &seen.symbols,
            Where::Text => &seen.texts,
        };
        if !names.contains(entry.name) {
            continue;
        }
        let covered: Vec<&str> = entry
            .categories
            .iter()
            .copied()
            .filter(|category| declared.contains(*category))
            .collect();
        let kept = entry.name == FSTAT
            && fstat::known_callers(build, executable, slice)? == FstatVerdict::Known;
        match (kept, covered.as_slice()) {
            (true, ["FileTimestamp"]) => {}
            (true, _) => build.console_line(KEPT_FSTAT_LINE)?,
            (false, []) => missing.push(format!(
                "{} needs {}",
                entry.name,
                categories_text(entry.categories)
            )),
            (false, ["FileTimestamp"]) => missing.push(format!(
                "{} is refused even with {CATEGORY_PREFIX}FileTimestamp declared",
                entry.name
            )),
            (false, _) => {}
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    let slice_note = slice
        .map(|slice| format!(" ({slice} slice)"))
        .unwrap_or_default();
    Err(Failure::step_failed(format!(
        "PrivacyInfo.xcprivacy: {}{slice_note}",
        missing.join(", ")
    )))
}

fn categories_text(categories: &[&str]) -> String {
    categories
        .iter()
        .map(|category| format!("{CATEGORY_PREFIX}{category}"))
        .collect::<Vec<_>>()
        .join(" or ")
}
