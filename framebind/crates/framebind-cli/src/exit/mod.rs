//! The tool's exit codes, and the failure every command returns.

use std::fmt;
use std::process::ExitCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Exit 0.
    Done,
    /// Exit 1: a tool ran and failed, or a check of its result did.
    StepFailed,
    /// Exit 2: a tool, a file or a version is missing or wrong.
    Setup,
    /// Exit 64, `EX_USAGE` of `sysexits.h`.
    BadArguments,
}

impl Outcome {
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

/// Why a command stopped.
///
/// The message is for standard error. It names files, keys, tools and versions, and never quotes a
/// value from a file, a tool's output or an argument.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    outcome: Outcome,
    message: Option<String>,
}

impl Failure {
    pub(crate) fn step_failed(message: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::StepFailed,
            message: Some(message.into()),
        }
    }

    pub(crate) fn setup(message: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::Setup,
            message: Some(message.into()),
        }
    }

    /// The usage line is printed below the message.
    pub(crate) fn bad_arguments(message: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::BadArguments,
            message: Some(message.into()),
        }
    }

    /// The reader of standard output closed it, as `head` does. The run ends with exit 0.
    pub(crate) const fn output_closed() -> Self {
        Self {
            outcome: Outcome::Done,
            message: None,
        }
    }

    pub(crate) const fn outcome(&self) -> Outcome {
        self.outcome
    }

    /// `None` when standard output was closed.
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
