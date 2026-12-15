//! `framebind doctor`: checks the machine and, inside an app's folder, the app, as the spec's
//! table of checks lists them, and prints one line per check (`ok`, `warn` or `fail`, with what
//! it found) and the fix for this OS under each `fail`. Exit 0 when no check fails, 2 otherwise.
//!
//! Every check runs before the report prints, since a row early in the report (the SDK) reads
//! what a later one finds (the app's `sdk.dir`). A row prints fixed sentences, the versions it
//! found, and nothing else: no path, serial or other value read from a file or a tool is in the
//! report (`-v` shows each command line).

mod checks;
mod hints;

#[cfg(test)]
mod tests;

use crate::arguments::DoctorOptions;
use crate::exit::Failure;
use crate::output;
use crate::system::System;

/// What a check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Ok,
    /// Worth knowing, and no reason to fail: no device, a registry not reachable, a check that
    /// needs a part another row reports missing.
    Warn,
    Fail,
}

impl Level {
    /// The word that starts the row, padded to one width.
    const fn word(self) -> &'static str {
        match self {
            Self::Ok => "ok  ",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

/// The checks, in the order the report prints them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    Rustup,
    Toolchain,
    Targets,
    Cargo,
    CargoNdk,
    Jdk,
    Sdk,
    CommandLineTools,
    Packages,
    Licences,
    Device,
    /// The registries as one row, when they are not checked (`--offline`, no `curl`).
    Registries,
    CratesIo,
    MavenCentral,
    PluginPortal,
    AppVersion,
    AppManifest,
    AppWrapper,
}

impl Check {
    /// The name the row prints.
    const fn name(self) -> &'static str {
        match self {
            Self::Rustup => "rustup",
            Self::Toolchain => "Rust toolchain",
            Self::Targets => "Android targets",
            Self::Cargo => "cargo",
            Self::CargoNdk => "cargo-ndk",
            Self::Jdk => "JDK",
            Self::Sdk => "Android SDK",
            Self::CommandLineTools => "SDK command-line tools",
            Self::Packages => "SDK packages",
            Self::Licences => "SDK licences",
            Self::Device => "device",
            Self::Registries => "registries",
            Self::CratesIo => "crates.io",
            Self::MavenCentral => "Maven Central",
            Self::PluginPortal => "Gradle Plugin Portal",
            Self::AppVersion => "app version",
            Self::AppManifest => "app manifest",
            Self::AppWrapper => "app Gradle wrapper",
        }
    }
}

/// One line of the report, and its fix line under a `fail`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    check: Check,
    level: Level,
    /// What the check found: a fixed sentence, with found versions only.
    found: String,
    /// The fix for this OS; set on a `fail` row only.
    fix: Option<String>,
}

impl Row {
    fn ok(check: Check, found: impl Into<String>) -> Self {
        Self {
            check,
            level: Level::Ok,
            found: found.into(),
            fix: None,
        }
    }

    fn warn(check: Check, found: impl Into<String>) -> Self {
        Self {
            check,
            level: Level::Warn,
            found: found.into(),
            fix: None,
        }
    }

    fn fail(check: Check, found: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            check,
            level: Level::Fail,
            found: found.into(),
            fix: Some(fix.into()),
        }
    }
}

/// Every row of one run, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Report {
    rows: Vec<Row>,
}

impl Report {
    /// The report's text: `<level> <check>: <found>`, and `     fix: <fix>` under a `fail`.
    fn render(&self) -> String {
        let mut text = String::new();
        for row in &self.rows {
            text.push_str(&format!(
                "{} {}: {}\n",
                row.level.word(),
                row.check.name(),
                row.found
            ));
            if let Some(fix) = &row.fix {
                text.push_str(&format!("     fix: {fix}\n"));
            }
        }
        text
    }

    /// Exit 0 when no row fails (warnings allowed), 2 otherwise.
    fn verdict(&self) -> Result<(), Failure> {
        let failed = self
            .rows
            .iter()
            .filter(|row| row.level == Level::Fail)
            .count();
        match failed {
            0 => Ok(()),
            1 => Err(Failure::setup(
                "1 check of framebind doctor failed; the fix is under it",
            )),
            _ => Err(Failure::setup(format!(
                "{failed} checks of framebind doctor failed; each fix is under its check"
            ))),
        }
    }
}

/// Runs every check, prints the report on standard output, and ends with its verdict. `--fix`
/// is not in this build: the checks run and a sentence says so.
pub(crate) fn run(
    options: &DoctorOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<(), Failure> {
    let report = checks::report(system, verbose, options.offline)?;
    output::write_out(&report.render())?;
    if options.fix {
        output::write_error(
            "framebind doctor --fix is not in this build; run the fix lines above yourself\n",
        );
    }
    report.verdict()
}
