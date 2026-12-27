//! Whether a release holds a path of the machine that built it. Rust keeps the names of source
//! files for its panic messages, `/home/<name>/.cargo/registry/...` among them, unless the release
//! profile has `trim-paths`, and Swift does unless `swiftc` is told otherwise. The desktop builds look
//! into the program, the Apple builds into every file of the bundle.
//!
//! A file is read in pieces that overlap, so a path that lies across two is found. Neither the
//! paths nor what is found is printed.
//!
//! A folder of one part, such as `/src` of a container, is also a part of other paths:
//! `/rustc/<hash>/library/std/src/path.rs` is in every Rust program. So it counts only where a path
//! can start: after a byte that no path holds, or after `.rs`, since the compiler writes one file's
//! name straight behind another's. Where such a folder follows other text, it is missed. A folder of
//! two parts or more counts wherever it is.
//!
//! On Windows a path starts with its drive, so none of this applies there. Rust writes such a path
//! with either separator, and Windows takes a letter in either case, so both are compared as one. A
//! path stored in two bytes a letter, or with its backslashes doubled, is not looked for.

#[cfg(test)]
mod tests;

use std::path::{Component, Path, PathBuf};

use crate::binary::{BinaryError, ByteSource, any_piece};
use crate::system::{Os, System};
use crate::tools::{absolute_variable, home};

/// How much before a text decides whether a path starts there: `.rs`.
const CONTEXT_BYTES: usize = 3;

/// A folder that would name the builder.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Folder {
    /// Its path with a separator behind it, never empty; a Windows path in the form of [`folded`].
    text: Vec<u8>,
    /// Whether the path has one part only, and could be a part of another one.
    is_short: bool,
    is_windows: bool,
}

/// `byte` of a Windows path, with one separator and one case.
fn folded(byte: u8) -> u8 {
    if byte == b'/' {
        b'\\'
    } else {
        byte.to_ascii_lowercase()
    }
}

impl Folder {
    /// The folder at `path`; none for the root folder, which is in every path, and for a path that is
    /// not UTF-8.
    pub(crate) fn new(os: Os, path: &Path) -> Option<Self> {
        if os == Os::Windows {
            return Self::on_windows(path.to_str()?);
        }
        let parts = path
            .components()
            .filter(|part| matches!(part, Component::Normal(_)))
            .count();
        let text = path.to_str()?.trim_end_matches('/');
        (parts > 0).then(|| Self {
            text: format!("{text}/").into_bytes(),
            is_short: parts == 1,
            is_windows: false,
        })
    }

    /// The folder at `path`, whose first part is its drive or its server.
    /// Without the start of the long form (`\\?\`), which is before the path only where a program
    /// asked for it.
    fn on_windows(path: &str) -> Option<Self> {
        let mut text: Vec<u8> = path.bytes().map(folded).collect();
        if let Some(server) = text.strip_prefix(br"\\?\unc\") {
            text = [&br"\\"[..], server].concat();
        } else if let Some(plain) = text.strip_prefix(br"\\?\") {
            text = plain.to_vec();
        }
        let parts = text.split(|byte| *byte == b'\\');
        if parts.filter(|part| !part.is_empty()).count() < 2 {
            return None;
        }
        while text.last() == Some(&b'\\') {
            text.pop();
        }
        text.push(b'\\');
        Some(Self {
            text,
            is_short: false,
            is_windows: true,
        })
    }

    /// Whether `bytes` hold the folder with an end past `seen`, the bytes that were searched before.
    fn is_in(&self, bytes: &[u8], seen: usize) -> bool {
        let length = self.text.len();
        let first = (seen + 1).saturating_sub(length);
        bytes
            .windows(length)
            .enumerate()
            .skip(first)
            .any(|(at, window)| self.is_text(window) && (!self.is_short || starts_path(bytes, at)))
    }
}

impl Folder {
    fn is_text(&self, window: &[u8]) -> bool {
        if self.is_windows {
            window
                .iter()
                .copied()
                .map(folded)
                .eq(self.text.iter().copied())
        } else {
            window == self.text
        }
    }
}

/// Whether a path can start at `at` of `bytes`.
fn starts_path(bytes: &[u8], at: usize) -> bool {
    let before = &bytes[..at];
    before.ends_with(b".rs")
        || before.last().is_none_or(|byte| {
            !(byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        })
}

/// The folders that would name the builder: the home folder, on Windows the user's profile too (where
/// Cargo's folder is, also when a shell sets `HOME`), Cargo's own and rustup's when `CARGO_HOME` and
/// `RUSTUP_HOME` move them, and the build's `own` (the app's, and cargo's target folder where it is
/// known). A folder reached through a link counts in both forms, since some tools write its real path,
/// and one with a space also as a file URL writes it.
pub(crate) fn folders(system: &dyn System, own: &[&Path]) -> Vec<Folder> {
    let os = system.os();
    let home = home(system);
    let profile = (os == Os::Windows)
        .then(|| absolute_variable(system, "USERPROFILE"))
        .flatten();
    let moved = ["CARGO_HOME", "RUSTUP_HOME"].map(|name| absolute_variable(system, name));
    let named = [home, profile].into_iter().chain(moved).flatten();
    let mut found: Vec<Folder> = Vec::new();
    for path in named.chain(own.iter().map(|folder| folder.to_path_buf())) {
        let real = system.resolve(&path).ok();
        for form in std::iter::once(path).chain(real) {
            let url = form
                .to_str()
                .filter(|text| text.contains(' '))
                .map(|text| PathBuf::from(text.replace(' ', "%20")));
            for text in std::iter::once(form.clone()).chain(url) {
                let folder = Folder::new(os, &text).filter(|folder| !found.contains(folder));
                found.extend(folder);
            }
        }
    }
    found
}

/// Whether `source` holds one of `folders`.
pub(crate) fn holds_any<S: ByteSource + ?Sized>(
    source: &S,
    folders: &[Folder],
) -> Result<bool, BinaryError> {
    let longest = folders.iter().map(|folder| folder.text.len()).max();
    let overlap = longest.unwrap_or(0) + CONTEXT_BYTES;
    any_piece(source, overlap, &|bytes, seen| {
        folders.iter().any(|folder| folder.is_in(bytes, seen))
    })
}
