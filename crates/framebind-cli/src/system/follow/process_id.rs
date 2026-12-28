//! Which processes may be signalled. `tests/apple_build.rs` includes this file by its path, so its
//! tests follow the same rule.

use std::io;

/// An id that is safe to pass to `kill`.
///
/// `kill` takes 0 as the caller's own group and -1 as every process of the user, and a number over
/// `i32::MAX` may become negative. The group of process 1 would be -1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProcessId(i32);

impl ProcessId {
    /// `ErrorKind::InvalidInput` for a number below 2 or over `i32::MAX`.
    pub(crate) fn new(id: u32) -> io::Result<Self> {
        i32::try_from(id)
            .ok()
            .filter(|id| *id >= 2)
            .map(Self)
            .ok_or_else(|| io::ErrorKind::InvalidInput.into())
    }

    /// Reads an id that a process wrote as text.
    pub(crate) fn parse(text: &str) -> io::Result<Self> {
        let id = text
            .trim()
            .parse()
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        Self::new(id)
    }

    /// The argument of `kill` for the process.
    pub(crate) fn process(self) -> String {
        self.0.to_string()
    }

    /// The argument of `kill` for the group the process leads, after `--`.
    pub(crate) fn group(self) -> String {
        format!("-{}", self.0)
    }
}
