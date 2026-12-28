//! Finds the callers of `_fstat` in an iPhone executable.
//!
//! Rust's standard library and `objc2` call it to print a backtrace and to look up the system's
//! version, whatever the app does. No reason in Apple's required-reason list fits those lookups, so
//! these callers are accepted and any other is not.
//!
//! The disassembly of `otool` is searched for calls. A call through a pointer or to a bare address
//! is not seen. `scripts/build-apple.sh` makes the same check (`keeps_known_fstat`).

use std::path::Path;

use super::steps::Build;
use crate::exit::Failure;

/// The sections with Rust and Swift code, and those with the linker's stubs. Any other code section
/// fails the check.
const READ_SECTIONS: [&str; 2] = ["__text", "__text_cold"];
const KNOWN_SECTIONS: [&str; 4] = [
    "__TEXT,__text",
    "__TEXT,__text_cold",
    "__TEXT,__stubs",
    "__TEXT,__objc_stubs",
];

/// `Unknown` also when no caller was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FstatVerdict {
    Known,
    Unknown,
}

/// Reads the code of `executable`.
pub(super) fn known_callers(build: &Build<'_>, executable: &Path) -> Result<FstatVerdict, Failure> {
    let mut sections = SectionReader::default();
    let listing = build.tool_invocation("otool").arg("-l").arg(executable);
    build.lines("otool-sections", listing, &mut |line| sections.read(line))?;
    if sections.unknown.is_some() {
        return Err(Failure::step_failed(
            "otool: the _fstat check does not read a code section of the executable",
        ));
    }
    let mut callers = CallerReader::default();
    for section in READ_SECTIONS {
        let disassembly = build
            .tool_invocation("otool")
            .args(["-v", "-V", "-s", "__TEXT", section])
            .arg(executable);
        build.lines(&format!("otool-text{section}"), disassembly, &mut |line| {
            callers.read(line)
        })?;
    }
    Ok(callers.verdict())
}

/// Reads `otool -l` and keeps the first code section that is not in [`KNOWN_SECTIONS`].
#[derive(Default)]
pub(super) struct SectionReader {
    section: String,
    segment: String,
    pub(super) unknown: Option<String>,
}

impl SectionReader {
    pub(super) fn read(&mut self, line: &str) {
        let mut words = line.split_whitespace();
        let (Some(key), Some(value)) = (words.next(), words.next()) else {
            return;
        };
        match key {
            "sectname" => value.clone_into(&mut self.section),
            "segname" => value.clone_into(&mut self.segment),
            "flags" if self.unknown.is_none() && holds_only_instructions(value) => {
                let name = format!("{},{}", self.segment, self.section);
                if !KNOWN_SECTIONS.contains(&name.as_str()) {
                    self.unknown = Some(name);
                }
            }
            _ => {}
        }
    }
}

/// Whether the flag `S_ATTR_PURE_INSTRUCTIONS` (`0x80000000`) is set.
fn holds_only_instructions(flags: &str) -> bool {
    flags.len() == 10
        && flags
            .strip_prefix("0x")
            .and_then(|digits| digits.chars().next())
            .is_some_and(|top| matches!(top, '8'..='9' | 'a'..='f'))
}

/// Reads the disassembly line by line. `callers` counts the calls of `_fstat`, `others` the calls
/// from functions that are not accepted.
#[derive(Default)]
pub(super) struct CallerReader {
    caller: String,
    callers: usize,
    others: usize,
}

impl CallerReader {
    pub(super) fn read(&mut self, line: &str) {
        if is_label(line) {
            line.clone_into(&mut self.caller);
            return;
        }
        let known = is_version_lookup(&self.caller);
        if line.ends_with(": _fstat") {
            self.callers += 1;
            if !known && !is_backtrace_or_read_inner(&self.caller) {
                self.others += 1;
            }
        }
        if calls_fs_read(line) && !known && !is_fs_read_caller(&self.caller) {
            self.others += 1;
        }
    }

    pub(super) fn verdict(&self) -> FstatVerdict {
        if self.callers > 0 && self.others == 0 {
            FstatVerdict::Known
        } else {
            FstatVerdict::Unknown
        }
    }
}

/// The line with a function's name. An instruction's line starts with its address.
fn is_label(line: &str) -> bool {
    line.ends_with(':')
        && line
            .chars()
            .next()
            .is_some_and(|first| !matches!(first, '0'..='9' | 'a'..='f' | ' ' | '\t'))
}

/// The version lookup of `objc2` or of the standard library.
fn is_version_lookup(caller: &str) -> bool {
    const STD_LOOKUP: &str = "_3std3sys16platform_version6darwin";
    if caller.contains(STD_LOOKUP) {
        return true;
    }
    let Some((_, after_objc)) = caller.split_once("objc2") else {
        return false;
    };
    let Some((_, after_version)) = after_objc.split_once("os_version") else {
        return false;
    };
    after_version.ends_with("14lookup_version:") || after_version.ends_with("18version_from_plist:")
}

/// The standard library's backtrace printer, or the inner function of `std::fs::read`.
fn is_backtrace_or_read_inner(caller: &str) -> bool {
    caller.ends_with("_3std12backtrace_rs9symbolize5gimli4mmap:")
        || caller.ends_with("_3std2fs4read5inner:")
}

/// A call of `std::fs::read`.
fn calls_fs_read(line: &str) -> bool {
    let Some((_, target)) = line.rsplit_once([' ', '\t']) else {
        return false;
    };
    target
        .strip_prefix('_')
        .is_some_and(|rest| rest.contains("_3std2fs4read"))
}

/// `std::fs::read` itself.
fn is_fs_read_caller(caller: &str) -> bool {
    const READ_WRAPPER: &str = "_3std2fs4readR";
    caller.ends_with(':')
        && caller
            .rfind(READ_WRAPPER)
            .is_some_and(|at| !caller[at + READ_WRAPPER.len()..].contains([' ', '\t']))
}
