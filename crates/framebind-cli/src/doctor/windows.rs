//! The Windows rows of `framebind doctor`: what a build needs (the version of Windows, the MSVC
//! target, the C++ build tools, the Windows SDK) and what only running the app or packing it needs
//! (Direct3D 11, Vulkan, long paths, `tar.exe`). On any other OS each row is "not applicable on
//! this OS" and no tool runs.
//!
//! A row fails only for what a build needs, as the Linux rows do. The rows read variables, files
//! and the answers of `rustc -vV`, `reg.exe query` and `vswhere.exe` (`tools::windows`); none loads
//! a library or writes the registry. A path, a driver's entry and a variable's value are never
//! printed: a row prints fixed sentences, counts, build numbers and the names of the variables it
//! found set. `--fix` adds the MSVC target to the pinned toolchain and nothing else: Visual Studio
//! asks for a licence and for the administrator.

use std::path::Path;

use super::checks::{Channel, Host, InstalledTargets, Machine, names_list, targets_row};
use super::linux::set_variable;
use super::{Check, Row, hints};
use crate::system::Os;
use crate::tools::windows::{self, Lookup, MIN_WINDOWS_BUILD, Processor, Registry, ToolsKind};

/// The ten checks, in the report's order.
const WINDOWS_CHECKS: [Check; 10] = [
    Check::WindowsVersion,
    Check::MsvcTarget,
    Check::CppBuildTools,
    Check::WindowsSdk,
    Check::Direct3D11,
    Check::VulkanRuntime,
    Check::VulkanDrivers,
    Check::VulkanVariables,
    Check::LongPaths,
    Check::ArchiveTool,
];

/// The variables that make the Vulkan loader look elsewhere.
const VULKAN_VARIABLES: [&str; 5] = [
    "VK_ICD_FILENAMES",
    "VK_DRIVER_FILES",
    "VK_ADD_DRIVER_FILES",
    "VK_LAYER_PATH",
    "VK_INSTANCE_LAYERS",
];

// What the Windows host draws with: Direct3D 11 on the GPU, then Vulkan, then Direct3D 11 on the
// CPU (WARP), so with Direct3D 11 there no app needs Vulkan. `tests/pins.rs` holds the order.
const DIRECT3D_MISSING: &str = "d3d11.dll not found: an app draws with Vulkan on this PC";
const VULKAN_NOT_NEEDED: &str = "not found, not needed: an app draws with Direct3D 11 first";
const VULKAN_MISSING: &str =
    "vulkan-1.dll not found, nor d3d11.dll: an app finds nothing to draw with";
const DRIVERS_NOT_NEEDED: &str =
    "none in the registry, not needed: an app draws with Direct3D 11 first";
const DRIVERS_MISSING: &str = "none in the registry, so an app may find nothing to draw with; one \
                               from the Microsoft Store is not looked for";

/// The ten rows, in the report's order. `host` asks `rustc` for the triple the toolchain checked
/// is for, and runs only where the rows apply.
pub(super) fn rows(
    machine: &Machine<'_>,
    channel: &Channel,
    installed: &InstalledTargets,
    host: impl FnOnce() -> Host,
) -> Vec<Row> {
    if machine.os != Os::Windows {
        return WINDOWS_CHECKS.map(Row::not_applicable).into();
    }
    if !machine.windows() {
        return WINDOWS_CHECKS
            .map(|check| Row::not_in_platforms(check, "windows"))
            .into();
    }
    let run = |program: &Path, words: &[&str]| machine.tool(program, words);
    let registry = Registry::open(machine.system, &run);
    let registry = registry.as_ref().map_err(|why| *why);
    let direct3d = windows::system_file(machine.system, "d3d11.dll").is_some();
    let mut rows = vec![version_row(registry)];
    rows.extend(build_rows(machine, channel, installed, &host(), registry));
    rows.extend([
        direct3d_row(direct3d),
        runtime_row(machine, direct3d),
        drivers_row(registry, direct3d),
        variables_row(machine),
        long_paths_row(registry),
        archive_row(machine),
    ]);
    rows
}

/// The registry, or why its rows are not checked.
type Opened<'a> = Result<&'a Registry<'a>, &'static str>;

fn version_row(registry: Opened<'_>) -> Row {
    let check = Check::WindowsVersion;
    match registry.map(Registry::windows_build) {
        Ok(build) if build >= MIN_WINDOWS_BUILD => Row::ok(check, format!("build {build}")),
        Ok(build) => Row::fail(check, format!("build {build}"), hints::windows_version()),
        Err(why) => Row::warn(check, why),
    }
}

/// The three rows that depend on the processor an app is built for, which is the toolchain's own.
fn build_rows(
    machine: &Machine<'_>,
    channel: &Channel,
    installed: &InstalledTargets,
    host: &Host,
    registry: Opened<'_>,
) -> [Row; 3] {
    let checks = [Check::MsvcTarget, Check::CppBuildTools, Check::WindowsSdk];
    let host = match host {
        Ok(host) => host,
        Err(why) => return checks.map(|check| Row::warn(check, *why)),
    };
    let Some(processor) = Processor::of_host(host) else {
        let found = "the Rust toolchain is for a processor this version builds no Windows app for";
        return checks.map(|check| match check {
            Check::MsvcTarget => Row::fail(check, found, hints::windows_target()),
            _ => Row::warn(
                check,
                "not checked: needs a toolchain for x86_64 or aarch64",
            ),
        });
    };
    [
        targets_row(
            machine,
            Check::MsvcTarget,
            channel,
            installed,
            &[processor.target()],
        ),
        build_tools_row(machine, processor),
        sdk_row(machine, registry, processor),
    ]
}

fn build_tools_row(machine: &Machine<'_>, processor: Processor) -> Row {
    let check = Check::CppBuildTools;
    let run = |program: &Path, words: &[&str]| machine.tool(program, words);
    match windows::build_tools(machine.system, &run, processor) {
        Lookup::Found(tools) => Row::ok(
            check,
            match tools.kind {
                ToolsKind::Released => "found",
                ToolsKind::Preview => "found, in a preview of Visual Studio",
                ToolsKind::Other => "found, an older toolset or an incomplete Visual Studio",
            },
        ),
        Lookup::Missing => Row::fail(check, "not found", hints::cpp_build_tools(processor)),
        Lookup::Unread(why) => Row::warn(check, why),
    }
}

fn sdk_row(machine: &Machine<'_>, registry: Opened<'_>, processor: Processor) -> Row {
    let check = Check::WindowsSdk;
    let registry = match registry {
        Ok(registry) => registry,
        Err(why) => return Row::warn(check, why),
    };
    match windows::windows_sdk(machine.system, registry, processor) {
        Lookup::Found(sdk) if sdk.links => Row::ok(check, format!("10.0.{}", sdk.build)),
        Lookup::Found(sdk) => Row::warn_with_fix(
            check,
            format!(
                "10.0.{} is whole, but Rust links with another version, which lacks libraries for \
                 this processor",
                sdk.build
            ),
            hints::windows_sdk_libraries(),
        ),
        Lookup::Missing => Row::fail(
            check,
            format!(
                "no version from 10.0.{MIN_WINDOWS_BUILD} on with the libraries for this processor"
            ),
            hints::windows_sdk(),
        ),
        Lookup::Unread(why) => Row::warn(check, why),
    }
}

fn direct3d_row(direct3d: bool) -> Row {
    if direct3d {
        Row::ok(Check::Direct3D11, "found")
    } else {
        Row::warn(Check::Direct3D11, DIRECT3D_MISSING)
    }
}

/// `System32` alone, the one folder the app loads it from.
fn runtime_row(machine: &Machine<'_>, direct3d: bool) -> Row {
    if windows::system_file(machine.system, "vulkan-1.dll").is_some() {
        Row::ok(Check::VulkanRuntime, "found")
    } else if direct3d {
        Row::ok(Check::VulkanRuntime, VULKAN_NOT_NEEDED)
    } else {
        Row::warn(Check::VulkanRuntime, VULKAN_MISSING)
    }
}

/// The registry alone, so a driver that comes as a package of the Microsoft Store, which the loader
/// finds too, is not counted, and the sentence says so.
fn drivers_row(registry: Opened<'_>, direct3d: bool) -> Row {
    let check = Check::VulkanDrivers;
    match registry.and_then(Registry::vulkan_drivers) {
        Err(why) => Row::warn(check, why),
        Ok(0) if direct3d => Row::ok(check, DRIVERS_NOT_NEEDED),
        Ok(0) => Row::warn(check, DRIVERS_MISSING),
        Ok(1) => Row::ok(check, "1 driver entry"),
        Ok(count) => Row::ok(check, format!("{count} driver entries")),
    }
}

fn variables_row(machine: &Machine<'_>) -> Row {
    let check = Check::VulkanVariables;
    let set: Vec<&str> = VULKAN_VARIABLES
        .into_iter()
        .filter(|name| set_variable(machine, name).is_some())
        .collect();
    let (verb, them) = match set.len() {
        0 => return Row::ok(check, "none set"),
        1 => ("is", "it names"),
        _ => ("are", "they name"),
    };
    Row::warn(
        check,
        format!(
            "{} {verb} set: an app that is not elevated may load Vulkan drivers or layers from a \
             place {them}",
            names_list(&set)
        ),
    )
}

fn long_paths_row(registry: Opened<'_>) -> Row {
    let check = Check::LongPaths;
    match registry.and_then(Registry::long_paths) {
        Ok(true) => Row::ok(check, "on"),
        Ok(false) => Row::warn(check, "off; keep the app's folder short"),
        Err(why) => Row::warn(check, why),
    }
}

fn archive_row(machine: &Machine<'_>) -> Row {
    if windows::system_file(machine.system, "tar.exe").is_some() {
        Row::ok(Check::ArchiveTool, "tar.exe found")
    } else {
        Row::warn(
            Check::ArchiveTool,
            "tar.exe not found; only the archive of a release build needs it",
        )
    }
}
