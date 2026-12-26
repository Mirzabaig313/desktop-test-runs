//! Linux's values, from the files that hold them.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::source::System;

/// The firmware's name of the computer (the kernel's `drivers/firmware/dmi-id.c`). A device
/// without this firmware, as most arm64 boards, has no such file.
const MODEL_FILE: &str = "/sys/class/dmi/id/product_name";

/// Where the system describes itself: the first one that is there, and that one alone
/// (`os-release`'s own page).
const OS_RELEASE_FILES: [&str; 2] = ["/etc/os-release", "/usr/lib/os-release"];

/// The most of one file that is read, 64 KiB. The rest is not read, and a line it cuts counts as
/// not there.
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// The machine the app runs on.
pub(crate) struct LinuxSystem {
    model_file: PathBuf,
    os_release_files: Vec<PathBuf>,
}

impl LinuxSystem {
    #[cfg_attr(
        not(target_os = "linux"),
        expect(dead_code, reason = "only the tests make this system elsewhere")
    )]
    pub(crate) fn new() -> LinuxSystem {
        LinuxSystem {
            model_file: MODEL_FILE.into(),
            os_release_files: OS_RELEASE_FILES.map(PathBuf::from).into(),
        }
    }
}

impl System for LinuxSystem {
    fn model(&self) -> Option<String> {
        let text = read_text(&self.model_file)?;
        let model = text.lines().next()?.trim();
        Some(model.to_owned())
    }

    fn os_version(&self) -> Option<String> {
        let text = self
            .os_release_files
            .iter()
            .find_map(|file| read_text(file))?;
        read_assignment(&text, "VERSION_ID")
    }
}

/// The whole lines within the first [`MAX_FILE_BYTES`] of `path`, with U+FFFD for what is not
/// UTF-8; `None` for a file that cannot be read.
fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    let read = File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES).read_to_end(&mut bytes))
        .ok()?;
    if read as u64 == MAX_FILE_BYTES {
        let whole = bytes.iter().rposition(|byte| *byte == b'\n').unwrap_or(0);
        bytes.truncate(whole);
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The value the lines of `text` give `name`, as a shell would read it: the last one counts.
fn read_assignment(text: &str, name: &str) -> Option<String> {
    let mut values = text.lines().filter_map(|line| {
        let (key, value) = line.trim().split_once('=')?;
        (key == name).then(|| unquote(value))
    });
    values.next_back().flatten()
}

/// `value` without its quotes; `None` for quotes that do not match. Between double quotes a
/// backslash stands before each character that means something to a shell; between single quotes
/// it is one like any other.
fn unquote(value: &str) -> Option<String> {
    if let Some(rest) = value.strip_prefix('\'') {
        let text = rest.strip_suffix('\'')?;
        return (!text.contains('\'')).then(|| text.to_owned());
    }
    let Some(rest) = value.strip_prefix('"') else {
        return Some(value.to_owned());
    };
    let mut text = String::with_capacity(rest.len());
    let mut chars = rest.chars();
    loop {
        match chars.next()? {
            '"' => return chars.next().is_none().then_some(text),
            '\\' => match chars.next()? {
                escaped @ ('"' | '\\' | '$' | '`') => text.push(escaped),
                other => text.extend(['\\', other]),
            },
            other => text.push(other),
        }
    }
}

#[cfg(test)]
mod tests;
