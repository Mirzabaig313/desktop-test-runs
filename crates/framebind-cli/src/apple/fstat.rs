//! Whether the callers of `_fstat` in an iPhone executable are the ones that stay linked whatever
//! the app does: std's backtrace printer, and the two lookups of the system's version (std's and
//! `objc2`'s). No reason of Apple's required-reason list fits the version lookups: they read
//! `SystemVersion.plist` when the sysctl fails, and always in the simulator.
//!
//! The disassembly (`otool -v -V -s __TEXT <section>`) is read as a stream, so an executable of
//! any size is read whole. A caller is the last line that ends in `:` and starts with a character
//! other than a hex digit, a space or a tab. Limits: it sees calls, so not a function held as a
//! plain pointer or in a table of data, nor a call `otool` shows as a bare address. It reads the
//! two sections Rust and Swift code is in; a third code section beside the linker's two of stubs
//! is a failed check. This is `keeps_known_fstat` of `scripts/build-apple.sh`.

use std::path::Path;

use super::steps::Build;
use crate::exit::Failure;
use crate::system::ErrorTo;

/// The code sections the check reads, and the stubs the linker adds; any other section that holds
/// only instructions fails the check.
const READ_SECTIONS: [&str; 2] = ["__text", "__text_cold"];
const KNOWN_SECTIONS: [&str; 4] = [
    "__TEXT,__text",
    "__TEXT,__text_cold",
    "__TEXT,__stubs",
    "__TEXT,__objc_stubs",
];

/// The answer: every caller of `_fstat` is known, or one is not (or none was found).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FstatVerdict {
    Known,
    Unknown,
}

/// Reads `otool -l` and then the two code sections of `executable` (the slice `slice` of a
/// universal one) and decides about the callers of `_fstat`.
pub(super) fn known_callers(
    build: &Build<'_>,
    executable: &Path,
    slice: Option<&str>,
) -> Result<FstatVerdict, Failure> {
    let suffix = slice.map(|slice| format!("-{slice}")).unwrap_or_default();
    let with_slice = |invocation: crate::system::Invocation| match slice {
        Some(slice) => invocation.args(["-arch", slice]),
        None => invocation,
    };
    let mut sections = SectionReader::default();
    let listing = with_slice(build.tool_invocation("otool"))
        .arg("-l")
        .arg(executable);
    build.lines(
        &format!("otool-sections{suffix}"),
        listing,
        ErrorTo::Kept,
        &mut |line| sections.read(line),
    )?;
    if sections.unknown.is_some() {
        return Err(Failure::step_failed(format!(
            "otool: the _fstat check does not read a code section of the executable{}",
            slice
                .map(|slice| format!(" ({slice} slice)"))
                .unwrap_or_default()
        )));
    }
    let mut callers = CallerReader::default();
    for section in READ_SECTIONS {
        let disassembly = with_slice(build.tool_invocation("otool"))
            .args(["-v", "-V", "-s", "__TEXT", section])
            .arg(executable);
        build.lines(
            &format!("otool-text{suffix}{section}"),
            disassembly,
            ErrorTo::Kept,
            &mut |line| callers.read(line),
        )?;
    }
    Ok(callers.verdict())
}

/// The sections of `otool -l` that hold only instructions (flag `0x80000000`), and the first
/// one that is not in [`KNOWN_SECTIONS`].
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

/// `flags` as `otool -l` prints it: ten characters, `0x` and eight hex digits, the top bit set.
fn holds_only_instructions(flags: &str) -> bool {
    flags.len() == 10
        && flags
            .strip_prefix("0x")
            .and_then(|digits| digits.chars().next())
            .is_some_and(|top| matches!(top, '8'..='9' | 'a'..='f'))
}

/// The state of the walk over the disassembly: the function being read, how many calls to
/// `_fstat` were seen and how many of them, or of `fs::read`, came from a caller that is not
/// known.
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

/// A function's name line: it ends in `:` and starts with something other than a hex digit, a
/// space or a tab, which an instruction's address does.
fn is_label(line: &str) -> bool {
    line.ends_with(':')
        && line
            .chars()
            .next()
            .is_some_and(|first| !matches!(first, '0'..='9' | 'a'..='f' | ' ' | '\t'))
}

/// `objc2`'s lookup of the system version, or std's own (`std::sys::platform_version::darwin`).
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

/// std's backtrace printer (it maps files) and `std::fs::read`'s inner function.
fn is_backtrace_or_read_inner(caller: &str) -> bool {
    caller.ends_with("_3std12backtrace_rs9symbolize5gimli4mmap:")
        || caller.ends_with("_3std2fs4read5inner:")
}

/// A call whose target, the last word of the line, is a symbol of `std::fs::read`.
fn calls_fs_read(line: &str) -> bool {
    let Some((_, target)) = line.rsplit_once([' ', '\t']) else {
        return false;
    };
    target
        .strip_prefix('_')
        .is_some_and(|rest| rest.contains("_3std2fs4read"))
}

/// A caller that is `std::fs::read` itself: a name `_3std2fs4readR...` with no blank after it.
fn is_fs_read_caller(caller: &str) -> bool {
    const READ_WRAPPER: &str = "_3std2fs4readR";
    caller.ends_with(':')
        && caller
            .rfind(READ_WRAPPER)
            .is_some_and(|at| !caller[at + READ_WRAPPER.len()..].contains([' ', '\t']))
}
