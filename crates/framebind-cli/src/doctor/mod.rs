//! `framebind doctor`: checks the machine and the app around the current folder, and prints a row
//! for each check with a fix below it.
//!
//! Inside an app, rows for platforms it is not for are `n/a`. Outside an app every row runs.
//!
//! A row holds fixed sentences, versions and counts. No path, serial or name from a file or a tool
//! is printed.
//!
//! Only the registry checks have a time limit. Any other tool that hangs, such as `adb devices`,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Ok,
    /// Worth knowing, but no reason to fail.
    Warn,
    Fail,
    /// For another system, or for a platform the app is not for.
    NotApplicable,
}

impl Level {
    /// Padded to one width.
    const fn word(self) -> &'static str {
        match self {
            Self::Ok => "ok  ",
            Self::Warn => "warn",
            Self::Fail => "fail",
            Self::NotApplicable => "n/a ",
        }
    }
}

/// In the report's order.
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
    /// One row for all three when they are not checked.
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
    SignTool,
    Direct3D11,
    VulkanRuntime,
    VulkanDrivers,
    VulkanVariables,
    LongPaths,
    ArchiveTool,
}

impl Check {
    /// The name in the report.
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
            Self::SignTool => "signing tool",
            Self::Direct3D11 => "Direct3D 11",
            Self::VulkanRuntime => "Vulkan runtime",
            Self::VulkanDrivers => "Vulkan drivers",
            Self::VulkanVariables => "Vulkan variables",
            Self::LongPaths => "long paths",
            Self::ArchiveTool => "archive tool",
        }
    }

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

    #[cfg(test)]
    const fn is_windows(self) -> bool {
        matches!(
            self,
            Self::WindowsVersion
                | Self::MsvcTarget
                | Self::CppBuildTools
                | Self::WindowsSdk
                | Self::SignTool
                | Self::Direct3D11
                | Self::VulkanRuntime
                | Self::VulkanDrivers
                | Self::VulkanVariables
                | Self::LongPaths
                | Self::ArchiveTool
        )
    }
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    check: Check,
    level: Level,
    /// A fixed sentence, with versions or counts.
    found: String,
    /// Always there on a failure, sometimes on a warning.
    fix: Option<String>,
    /// What `--fix` can install for this row.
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

    fn warn_with_fix(check: Check, found: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            fix: Some(fix.into()),
            ..Self::warn(check, found)
        }
    }

    /// The check is for another system.
    fn not_applicable(check: Check) -> Self {
        Self {
            level: Level::NotApplicable,
            ..Self::ok(check, "not applicable on this OS")
        }
    }

    /// The check is for a platform the app is not for.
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

    fn with_install(self, install: Install) -> Self {
        Self {
            install: Some(install),
            ..self
        }
    }
}

/// The rows in order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Report {
    rows: Vec<Row>,
}

impl Report {
    /// One line per row, with its fix below it.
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

    /// Exit 2 when a row failed. Warnings are fine.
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

/// Runs the checks and prints the report. `--fix` then offers to install what is missing.
pub(crate) fn run(
    options: &DoctorOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<(), Failure> {
    doctor(options, verbose, system, &mut output::write_out)
}

/// [`run`] with the writer of its text, for tests.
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
