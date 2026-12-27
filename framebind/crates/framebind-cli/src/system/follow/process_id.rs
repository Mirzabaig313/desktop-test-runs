//! The one place that decides which process or group may be signalled. `tests/apple_build.rs`
//! includes this file by its path, so the tests that signal a process hold the same rule.

use std::io;

/// The id of a process or of the group it leads, safe to hand to `kill`: 2 or more and no more
/// than an `i32` holds. To `kill`, 0 is the caller's own group, -1 is every process of the user
/// (so the group of process 1 is too), and a number over an `i32` may wrap to a negative one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProcessId(i32);

impl ProcessId {
    /// `id` when it may be signalled; any other number is `ErrorKind::InvalidInput`.
    pub(crate) fn new(id: u32) -> io::Result<Self> {
        i32::try_from(id)
            .ok()
            .filter(|id| *id >= 2)
            .map(Self)
            .ok_or_else(|| io::ErrorKind::InvalidInput.into())
    }

    /// The id a process wrote as text, with a line ending or without.
    pub(crate) fn parse(text: &str) -> io::Result<Self> {
        let id = text
            .trim()
            .parse()
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        Self::new(id)
    }

    /// The process alone, as an argument of `kill`.
    pub(crate) fn process(self) -> String {
        self.0.to_string()
    }

    /// The group the process leads, as an argument of `kill` after `--`.
    pub(crate) fn group(self) -> String {
        format!("-{}", self.0)
    }
}
