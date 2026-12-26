//! `framebind doctor`: checks the machine and, inside an app's folder, the app,
//! and prints one line per check (`ok`, `warn`, `fail` or `n/a`,
//! with what it found) and the fix for this OS under each `fail` and under a `warn` that has one.
//! Exit 0 when no check fails, 2 otherwise. `--fix` then offers the commands that install what a
//! failed row found missing (`fix`).
//!
//! The Apple rows (`apple`) hold on a Mac; on Linux and Windows each is `n/a` with "not
//! applicable on this OS". The signing identity row prints counts by kind and never a name, a
//! hash or a team id.
//!
//! The Linux rows (`linux`) hold on Linux in the same way: they fail only for what a build needs
//! and warn for what only running the app needs. The Windows rows (`windows`) hold on Windows, by
//! the same rule.
//!
//! Inside an app, the platforms its files name decide which rows
//! apply. An app that builds for neither `ios` nor `mac` reads the Apple rows as `n/a` ("not
//! applicable: the app's platforms do not include ios or mac"), runs none of their tools, and
//! `--fix` adds no Apple target; an app that has no `android` reads the Android rows and the
//! app's Gradle rows so; an app that has no `linux` reads the Linux rows so,
//! and one that has no `windows` the Windows rows. An app that builds for only one of `ios` and `mac` has the Apple
//! targets of that one checked and installed; the other Apple rows (Xcode, its tools and SDKs,
//! the identities, the simulator runtimes) run for any Apple app. The registry rows do not
//! depend on the platforms. Outside an app, and in an app whose manifest cannot be read, every
//! row runs.
//!
//! Every check runs before the report prints, since a row early in the report (the SDK) reads
//! what a later one finds (the app's `sdk.dir`). A row prints fixed sentences, the versions and
//! counts it found, and nothing else: no path, serial, name or other value read from a file or
//! a tool is in the report (`-v` shows each command line). No probe has a time-out of its own
//! except the registries' `curl --max-time`: a tool that hangs (`adb devices`, `xcrun simctl`)
//! holds the run.

mod apple;
mod checks;
mod fix;
mod hints;
mod linux;
mod windows;

#[cfg(test)]
mod tests;

use crate::arguments::DoctorOptions;
use crate::exit::Failure;
use crate::output;
use crate::system::System;
use fix::{Install, Printer};

/// What a check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Ok,
    /// Worth knowing, and no reason to fail: no device, a registry not reachable, a check that
    /// needs a part another row reports missing.
    Warn,
    Fail,
    /// The check holds on another OS only (the Apple rows off a Mac, the Linux rows off Linux,
    /// the Windows rows off Windows), or for a platform the app
    /// does not build for (the Apple rows of an Android app); it never fails the run.
    NotApplicable,
}

impl Level {
    /// The word that starts the row, padded to one width.
    const fn word(self) -> &'static str {
        match self {
            Self::Ok => "ok  ",
            Self::Warn => "warn",
            Self::Fail => "fail",
            Self::NotApplicable => "n/a ",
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
    AppleSettings,
    Xcode,
    XcodeVersion,
    XcodeTools,
    AppleSdks,
    AppleTargets,
    SigningIdentities,
    SimulatorRuntimes,
    DesktopSettings,
    CLibrary,
    CLinker,
    WaylandSession,
    Compositor,
    RuntimeLibraries,
    VulkanDriver,
    Fonts,
    LoaderVariables,
    WindowsVersion,
    MsvcTarget,
    CppBuildTools,
    WindowsSdk,
    Direct3D11,
    VulkanRuntime,
    VulkanDrivers,
    VulkanVariables,
    LongPaths,
    ArchiveTool,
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
            Self::AppleSettings => "Apple settings",
            Self::Xcode => "Xcode",
            Self::XcodeVersion => "Xcode version",
            Self::XcodeTools => "Command-line tools",
            Self::AppleSdks => "Apple SDKs",
            Self::AppleTargets => "Apple targets",
            Self::SigningIdentities => "signing identities",
            Self::SimulatorRuntimes => "simulator runtimes",
            Self::DesktopSettings => "desktop settings",
            Self::CLibrary => "C library",
            Self::CLinker => "C linker",
            Self::WaylandSession => "Wayland session",
            Self::Compositor => "compositor",
            Self::RuntimeLibraries => "runtime libraries",
            Self::VulkanDriver => "Vulkan driver",
            Self::Fonts => "fonts",
            Self::LoaderVariables => "loader variables",
            Self::WindowsVersion => "Windows version",
            Self::MsvcTarget => "MSVC target",
            Self::CppBuildTools => "C++ build tools",
            Self::WindowsSdk => "Windows SDK",
            Self::Direct3D11 => "Direct3D 11",
            Self::VulkanRuntime => "Vulkan runtime",
            Self::VulkanDrivers => "Vulkan drivers",
            Self::VulkanVariables => "Vulkan variables",
            Self::LongPaths => "long paths",
            Self::ArchiveTool => "archive tool",
        }
    }

    /// Whether this is one of the Apple rows, which hold on a Mac only.
    #[cfg(test)]
    const fn is_apple(self) -> bool {
        matches!(
            self,
            Self::Xcode
                | Self::XcodeVersion
                | Self::XcodeTools
                | Self::AppleSdks
                | Self::AppleTargets
                | Self::SigningIdentities
                | Self::SimulatorRuntimes
        )
    }

    /// Whether this is one of the Linux rows, which hold on Linux only.
    #[cfg(test)]
    const fn is_linux(self) -> bool {
        matches!(
            self,
            Self::CLibrary
                | Self::CLinker
                | Self::WaylandSession
                | Self::Compositor
                | Self::RuntimeLibraries
                | Self::VulkanDriver
                | Self::Fonts
                | Self::LoaderVariables
        )
    }

    /// Whether this is one of the Windows rows, which hold on Windows only.
    #[cfg(test)]
    const fn is_windows(self) -> bool {
        matches!(
            self,
            Self::WindowsVersion
                | Self::MsvcTarget
                | Self::CppBuildTools
                | Self::WindowsSdk
                | Self::Direct3D11
                | Self::VulkanRuntime
                | Self::VulkanDrivers
                | Self::VulkanVariables
                | Self::LongPaths
                | Self::ArchiveTool
        )
    }
}

/// One line of the report, and its fix line under a `fail`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    check: Check,
    level: Level,
    /// What the check found: a fixed sentence, with found versions only.
    found: String,
    /// The fix for this OS; set on a `fail` row, and on a `warn` row that has one.
    fix: Option<String>,
    /// What `--fix` installs for this row: set by the checks on a `fail` row it can install
    /// (see `fix::Install` for when), none on every other row.
    install: Option<Install>,
}

impl Row {
    fn ok(check: Check, found: impl Into<String>) -> Self {
        Self {
            check,
            level: Level::Ok,
            found: found.into(),
            fix: None,
            install: None,
        }
    }

    fn warn(check: Check, found: impl Into<String>) -> Self {
        Self {
            check,
            level: Level::Warn,
            found: found.into(),
            fix: None,
            install: None,
        }
    }

    /// A warning with the line that clears it.
    fn warn_with_fix(check: Check, found: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            fix: Some(fix.into()),
            ..Self::warn(check, found)
        }
    }

    /// A row of a check that holds on another OS.
    fn not_applicable(check: Check) -> Self {
        Self {
            level: Level::NotApplicable,
            ..Self::ok(check, "not applicable on this OS")
        }
    }

    /// A row of a check for a platform the app does not build for, as its files say.
    fn not_in_platforms(check: Check, platforms: &str) -> Self {
        Self {
            level: Level::NotApplicable,
            ..Self::ok(
                check,
                format!("not applicable: the app's platforms do not include {platforms}"),
            )
        }
    }

    fn fail(check: Check, found: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            check,
            level: Level::Fail,
            found: found.into(),
            fix: Some(fix.into()),
            install: None,
        }
    }

    /// This row with what `--fix` installs for it.
    fn with_install(self, install: Install) -> Self {
        Self {
            install: Some(install),
            ..self
        }
    }
}

/// Every row of one run, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Report {
    rows: Vec<Row>,
}

impl Report {
    /// The report's text: `<level> <check>: <found>`, and `     fix: <fix>` under a row with one.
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

/// Runs every check, prints the report on standard output, and ends with its verdict; with
/// `--fix`, first offers the commands that install what failed (`fix::run`).
pub(crate) fn run(
    options: &DoctorOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<(), Failure> {
    doctor(options, verbose, system, &mut output::write_out)
}

/// The steps of [`run`], each text it prints passed to `print`.
fn doctor(
    options: &DoctorOptions,
    verbose: bool,
    system: &dyn System,
    print: Printer<'_>,
) -> Result<(), Failure> {
    let report = checks::report(system, verbose, options.offline)?;
    print(&report.render())?;
    if options.fix {
        return fix::run(&report, options, verbose, system, print);
    }
    report.verdict()
}
