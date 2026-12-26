//! The tool's exit codes and the failure every command returns.
//!
//! A script tells a typo (64) from a missing tool or wrong setup (2) and from a tool that ran
//! and failed (1), as `scripts/build-apple.sh` does; `scripts/build-android.sh` uses 2 for both.

use std::fmt;
use std::process::ExitCode;

/// How a run of the tool ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Everything asked for was done: exit 0.
    Done,
    /// A step failed: a tool the command ran exited with an error, the APK check failed, or the
    /// install or launch failed: exit 1.
    StepFailed,
    /// Setup is missing or wrong: a required tool, file or version, the folder is not a
    /// Framebind app, or the app's Framebind version differs from the tool's: exit 2.
    Setup,
    /// The arguments are not ones the tool takes: exit 64.
    BadArguments,
}

impl Outcome {
    /// The process exit code of this outcome.
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Done => 0,
            Self::StepFailed => 1,
            Self::Setup => 2,
            Self::BadArguments => 64,
        }
    }
}

impl From<Outcome> for ExitCode {
    fn from(outcome: Outcome) -> Self {
        Self::from(outcome.code())
    }
}

/// Why a command stopped: its outcome and, except when standard output was closed, one fixed
/// ASCII sentence for standard error.
///
/// The sentence names files, keys, tools and versions; it never quotes a value read from a
/// properties or Gradle file, a tool's output or an argument.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    outcome: Outcome,
    message: Option<String>,
}

impl Failure {
    /// A step failed (exit 1).
    pub(crate) fn step_failed(message: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::StepFailed,
            message: Some(message.into()),
        }
    }

    /// Setup is missing or wrong (exit 2).
    pub(crate) fn setup(message: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::Setup,
            message: Some(message.into()),
        }
    }

    /// The arguments are refused (exit 64); the usage line follows the sentence.
    pub(crate) fn bad_arguments(message: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::BadArguments,
            message: Some(message.into()),
        }
    }

    /// Standard output's reader closed it (a broken pipe): the reader chose to stop, so the run
    /// stops with exit 0 and prints nothing more.
    pub(crate) const fn output_closed() -> Self {
        Self {
            outcome: Outcome::Done,
            message: None,
        }
    }

    /// How the run ends.
    pub(crate) const fn outcome(&self) -> Outcome {
        self.outcome
    }

    /// The sentence for standard error; none when standard output was closed.
    pub(crate) fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message().unwrap_or_default())
    }
}

impl std::error::Error for Failure {}

#[cfg(test)]
mod tests;
