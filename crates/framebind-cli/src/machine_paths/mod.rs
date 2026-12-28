//! Looks for paths of the building machine in a release.
//!
//! Rust keeps source file names such as `/home/<name>/.cargo/registry/...` for its panic messages
//! unless the profile sets `trim-paths`, and Swift does unless `swiftc` is told otherwise.
//!
//! A folder of one part, such as `/src` in a container, also occurs inside other paths: every Rust
//! program holds `/rustc/<hash>/library/std/src/path.rs`. It counts only where a path can start, so
//! one that follows other text is missed.
//!
//! Windows paths are compared with either separator and in either case. One stored as UTF-16 or
//! with doubled backslashes is not found.

#[cfg(test)]
mod tests;

use std::path::{Component, Path, PathBuf};

use crate::binary::{BinaryError, ByteSource, any_piece};
use crate::system::{Os, System};
use crate::tools::{absolute_variable, home};

/// How many bytes before a match [`starts_path`] looks at: the length of `.rs`.
const CONTEXT_BYTES: usize = 3;

/// A folder whose path would name the builder.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Folder {
    /// Ends in a separator. A Windows path is [`folded`].
    text: Vec<u8>,
    /// The path has one part, so it may occur inside another path.
    is_short: bool,
    is_windows: bool,
}

/// Makes `/` and `\` equal, and both cases of a letter.
fn folded(byte: u8) -> u8 {
    if byte == b'/' {
        b'\\'
    } else {
        byte.to_ascii_lowercase()
    }
}

impl Folder {
    /// `None` for the root folder, which every path holds, and for a path that is not UTF-8.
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

    /// `\\?\` is dropped, since other programs write the path without it.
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

    /// The first `seen` bytes were searched before. Only a match that ends behind them counts.
    fn is_in(&self, bytes: &[u8], seen: usize) -> bool {
        let length = self.text.len();
        let first = (seen + 1).saturating_sub(length);
        bytes
            .windows(length)
            .enumerate()
            .skip(first)
            .any(|(at, window)| self.is_text(window) && (!self.is_short || starts_path(bytes, at)))
    }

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

/// The compiler writes file names one behind the other, so a path can also follow `.rs`.
fn starts_path(bytes: &[u8], at: usize) -> bool {
    let before = &bytes[..at];
    before.ends_with(b".rs")
        || before.last().is_none_or(|byte| {
            !(byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        })
}

/// The folders that would name the builder: the home folder, those of Cargo and rustup when they
/// were moved, and the build's `own`.
///
/// On Windows the user's profile counts beside `HOME`, which a shell may set to another folder.
/// Each folder counts with its links followed too, and in the form of a file URL.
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
