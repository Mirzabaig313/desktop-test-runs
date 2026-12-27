//! The Windows rows of `doctor`: each answer that warns or fails with its fix line, on a healthy
//! Windows machine with one part changed, and the machines and apps where no row applies.
//!
//! Paths are joined with the same `Path::join` the lookups use, so they are one key on every
//! machine the tests run on.

use std::path::{Path, PathBuf};

use super::{Machine, TARGET_LIST, assert_fails_with};
use crate::arguments::DoctorOptions;
use crate::doctor::{Check, Level, Row, doctor};
use crate::system::Os;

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

pub(super) const PROGRAM_FILES: &str = r"C:\Program Files (x86)";
pub(super) const VISUAL_STUDIO: &str =
    r"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools";
/// The root as the SDK's installer writes it, with its last separator.
const KITS_ROOT: &str = r"C:\Program Files (x86)\Windows Kits\10\";

pub(super) const X64_TOOLS: &str = "Microsoft.VisualStudio.Component.VC.Tools.x86.x64";
const ARM64_TOOLS: &str = "Microsoft.VisualStudio.Component.VC.Tools.ARM64";

const BUILD_QUERY: [&str; 4] = [
    "query",
    r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
    "/v",
    "CurrentBuildNumber",
];
const DRIVERS_QUERY: [&str; 2] = ["query", r"HKLM\SOFTWARE\Khronos\Vulkan\Drivers"];
const DISPLAY_CLASS: &str =
    r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
const COMPONENT_CLASS: &str =
    r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{5c4c3332-344d-483c-8739-259e934c9cc8}";
const LONG_PATHS_QUERY: [&str; 4] = [
    "query",
    r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem",
    "/v",
    "LongPathsEnabled",
];

const BUILD_TOOLS_FIX: &str = "Install Visual Studio Build Tools with Desktop development with \
                               C++ (https://visualstudio.microsoft.com/downloads/), then open a \
                               new terminal";
const SDK_FIX: &str = "Install Visual Studio Build Tools with Desktop development with C++ and \
                       the Windows SDK selected (https://visualstudio.microsoft.com/downloads/), \
                       then open a new terminal";
const NO_REGISTRY: &str = "not checked: reg.exe cannot be run";
const REGISTRY_REFUSED: &str =
    "not checked: reg.exe reads nothing here; a policy of this PC may forbid it";

/// The rows that read the registry.
const REGISTRY_ROWS: [Check; 4] = [
    Check::WindowsVersion,
    Check::WindowsSdk,
    Check::VulkanDrivers,
    Check::LongPaths,
];

pub(super) fn system32(name: &str) -> PathBuf {
    Path::new(r"C:\Windows").join("System32").join(name)
}

pub(super) fn vswhere() -> PathBuf {
    Path::new(PROGRAM_FILES)
        .join("Microsoft Visual Studio")
        .join("Installer")
        .join("vswhere.exe")
}

fn sdk_folder(version: &str) -> PathBuf {
    Path::new(KITS_ROOT).join("Lib").join(version)
}

pub(super) fn sdk_library(version: &str, processor: &str) -> PathBuf {
    sdk_folder(version)
        .join("um")
        .join(processor)
        .join("kernel32.lib")
}

/// Puts the system's library and the C runtime of an SDK version there, for one processor.
pub(super) fn add_sdk(machine: &mut Machine, version: &str, processor: &str) {
    machine
        .fake
        .file(&sdk_library(version, processor), b"")
        .file(&runtime_library(version, processor), b"");
}

fn runtime_library(version: &str, processor: &str) -> PathBuf {
    sdk_folder(version)
        .join("ucrt")
        .join(processor)
        .join("libucrt.lib")
}

const SDK_QUERY: [&str; 5] = [
    "query",
    r"HKLM\SOFTWARE\Microsoft\Microsoft SDKs\Windows\v10.0",
    "/v",
    "InstallationFolder",
    "/reg:32",
];
const KITS_QUERY: [&str; 5] = [
    "query",
    r"HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots",
    "/v",
    "KitsRoot10",
    "/reg:32",
];

fn device_query(class: &str) -> [&str; 5] {
    ["query", class, "/s", "/v", "VulkanDriverName"]
}

/// The three runs of `vswhere.exe`: for a released Visual Studio with `component`, for a preview
/// with it, and for every installation.
fn tool_searches(component: &str) -> [Vec<&str>; 3] {
    let common = ["-products", "*", "-property", "installationPath", "-utf8"];
    let newest = ["-latest", "-requires", component];
    [
        [&newest[..], &common].concat(),
        [&["-prerelease"], &newest[..], &common].concat(),
        [&["-prerelease", "-all"], &common[..]].concat(),
    ]
}

/// `vswhere.exe` prints `outputs`, one for each of its runs.
fn vswhere_answers(machine: &mut Machine, component: &str, outputs: [&str; 3]) {
    for (search, output) in tool_searches(component).iter().zip(outputs) {
        machine.answer(&vswhere(), search, 0, &format!("{output}\r\n"), "");
    }
}

/// `vswhere.exe` finds a released Visual Studio in `output`, and nothing else.
pub(super) fn build_tools_answer(machine: &mut Machine, component: &str, output: &str) {
    vswhere_answers(machine, component, [output, "", ""]);
}

/// `reg.exe` prints the key and one line for each of `values`, or fails when there is none.
fn registry(machine: &mut Machine, query: &[&str], values: &[&str]) {
    let lines: String = values
        .iter()
        .map(|value| format!("    {value}\r\n"))
        .collect();
    let output = format!("\r\nHKEY_LOCAL_MACHINE\\KEY\r\n{lines}\r\n");
    let (code, output) = if values.is_empty() {
        (1, "")
    } else {
        (0, output.as_str())
    };
    machine.answer(&system32("reg.exe"), query, code, output, "");
}

/// The SDK's folder, and the C runtime's, as its installer writes them.
fn sdk_roots(machine: &mut Machine, system: &str, runtime: &str) {
    let folder = format!("InstallationFolder    REG_SZ    {system}");
    registry(machine, &SDK_QUERY, &[&folder]);
    let folder = format!("KitsRoot10    REG_SZ    {runtime}");
    registry(machine, &KITS_QUERY, &[&folder]);
}

pub(super) fn healthy_registry(machine: &mut Machine) {
    registry(
        machine,
        &BUILD_QUERY,
        &["CurrentBuildNumber    REG_SZ    26100"],
    );
    sdk_roots(machine, KITS_ROOT, KITS_ROOT);
    // Today's PC: the GPU's driver is listed with its device, and Khronos' key is not there.
    registry(machine, &DRIVERS_QUERY, &[]);
    let driver = r"VulkanDriverName    REG_SZ    C:\Windows\secret one\igvk64.json";
    registry(machine, &device_query(DISPLAY_CLASS), &[driver]);
    registry(machine, &device_query(COMPONENT_CLASS), &[]);
    registry(
        machine,
        &LONG_PATHS_QUERY,
        &["LongPathsEnabled    REG_DWORD    0x1"],
    );
}

fn windows() -> Machine {
    Machine::healthy(Os::Windows)
}

/// A machine whose toolchain is for ARM64, with the target and the tools for it.
fn arm64() -> Machine {
    let mut machine = windows();
    rustc_of(&mut machine, "aarch64-pc-windows-msvc");
    let rustup = machine.rustup();
    let installed = "aarch64-linux-android\nx86_64-linux-android\naarch64-pc-windows-msvc\n";
    machine.answer(&rustup, &TARGET_LIST, 0, installed, "");
    build_tools_answer(&mut machine, ARM64_TOOLS, VISUAL_STUDIO);
    machine
}

fn rustc_of(machine: &mut Machine, host: &str) {
    let rustc = machine.rustc();
    let output = format!("rustc 1.101.0 (stub)\r\nhost: {host}\r\n");
    machine.answer(&rustc, &["-vV"], 0, &output, "");
}

fn row(machine: &Machine, check: Check) -> Row {
    machine.report(true).row(check).clone()
}

/// Asserts row `check` warns with `found`, and that no fix is under it.
fn assert_warns(machine: &Machine, check: Check, found: &str) {
    let row = row(machine, check);
    assert_eq!(row.level, Level::Warn, "{row:?}");
    assert_eq!(row.found, found);
    assert_eq!(row.fix, None, "{row:?}");
}

/// The file names of the programs that ran.
fn programs(machine: &Machine) -> Vec<String> {
    machine
        .fake
        .invocations()
        .iter()
        .filter_map(|run| run.program().file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}

/// `doctor --fix`, answered `y`: what it printed.
fn fix(machine: &mut Machine) -> String {
    machine.fake.input("y");
    let options = DoctorOptions {
        fix: true,
        offline: true,
    };
    let mut printed = String::new();
    drop(doctor(&options, false, &machine.fake, &mut |text| {
        printed.push_str(text);
        Ok(())
    }));
    printed
}

#[test]
fn a_healthy_windows_machine_names_what_it_found() {
    let text = windows().report(true).render();
    for line in [
        "ok   Windows version: build 26100\n",
        "ok   MSVC target: x86_64-pc-windows-msvc\n",
        "ok   C++ build tools: found\n",
        "ok   Windows SDK: 10.0.26100\n",
        "ok   Direct3D 11: found\n",
        "ok   Vulkan runtime: found\n",
        "ok   Vulkan drivers: 1 driver entry\n",
        "ok   Vulkan variables: none set\n",
        "ok   long paths: on\n",
        "ok   archive tool: tar.exe found\n",
    ] {
        assert!(text.contains(line), "{line}in {text}");
    }
    assert!(!text.contains(PROGRAM_FILES), "{text}");
}

#[test]
fn every_windows_row_is_na_off_windows() {
    for os in [Os::MacOs, Os::Linux] {
        let machine = Machine::healthy(os);
        for check in WINDOWS_CHECKS {
            let row = row(&machine, check);
            assert_eq!(row.level, Level::NotApplicable, "{os:?} {check:?}");
            assert_eq!(row.found, "not applicable on this OS", "{os:?} {check:?}");
            assert_eq!(row.fix, None);
        }
    }
}

#[test]
fn every_windows_row_is_na_without_windows() {
    let mut machine = windows();
    machine.enter_app();
    machine.add_desktop_file("linux");
    // Each of these would warn or fail in an app with Windows.
    machine.fake.remove(&system32("d3d11.dll"));
    machine.fake.remove(&vswhere());
    machine.fake.variable("VK_LAYER_PATH", r"C:\layers");
    for check in WINDOWS_CHECKS {
        let row = row(&machine, check);
        assert_eq!(row.level, Level::NotApplicable, "{check:?}");
        assert_eq!(
            row.found, "not applicable: the app's platforms do not include windows",
            "{check:?}"
        );
    }
    for tool in ["rustc.exe", "reg.exe", "vswhere.exe"] {
        let ran = programs(&machine);
        assert!(!ran.iter().any(|name| name == tool), "{tool} ran");
    }
}

#[test]
fn an_app_with_windows_has_its_rows() {
    let mut machine = windows();
    machine.enter_app();
    machine.add_desktop_file("windows");
    for check in WINDOWS_CHECKS {
        assert_eq!(row(&machine, check).level, Level::Ok, "{check:?}");
    }
}

#[test]
fn a_build_below_17763_fails() {
    for (build, level) in [("17134", Level::Fail), ("17763", Level::Ok)] {
        let mut machine = windows();
        let line = format!("CurrentBuildNumber    REG_SZ    {build}");
        registry(&mut machine, &BUILD_QUERY, &[&line]);
        let row = row(&machine, Check::WindowsVersion);
        assert_eq!(row.level, level, "{build}");
        assert_eq!(row.found, format!("build {build}"));
        if level == Level::Fail {
            assert_fails_with(&row, "0.1.0 apps need Windows 10 version 1809 or newer");
        }
    }
}

/// `reg.exe` ends with 1 for a value that is not there and for a registry it may not read.
#[test]
fn a_refused_registry_fails_no_row() {
    for values in [&[][..], &["CurrentBuildNumber    REG_SZ    secret"][..]] {
        let mut machine = windows();
        registry(&mut machine, &BUILD_QUERY, values);
        for query in [
            &SDK_QUERY[..],
            &KITS_QUERY,
            &DRIVERS_QUERY,
            &device_query(DISPLAY_CLASS),
            &LONG_PATHS_QUERY,
        ] {
            registry(&mut machine, query, &[]);
        }
        for check in REGISTRY_ROWS {
            assert_warns(&machine, check, REGISTRY_REFUSED);
        }
        assert!(machine.report(true).verdict().is_ok());
    }
}

#[test]
fn no_reg_exe_leaves_its_rows_unchecked() {
    let mut machine = windows();
    machine.fake.remove(&system32("reg.exe"));
    // One on `PATH` is not looked at.
    let other = machine.tool(&machine.tools_bin.clone(), "reg");
    machine.fake.executable(&other);
    for check in REGISTRY_ROWS {
        assert_warns(&machine, check, NO_REGISTRY);
    }
}

#[test]
fn a_missing_msvc_target_fails() {
    let mut machine = windows();
    let rustup = machine.rustup();
    let installed = "aarch64-linux-android\nx86_64-linux-android\n";
    machine.answer(&rustup, &TARGET_LIST, 0, installed, "");
    let row = row(&machine, Check::MsvcTarget);
    assert_eq!(row.found, "missing: x86_64-pc-windows-msvc");
    assert_fails_with(
        &row,
        "rustup target add --toolchain 1.101.0 x86_64-pc-windows-msvc",
    );
}

/// `framebind build windows` names the MSVC target, so the toolchain's own triple does not matter.
#[test]
fn a_gnu_toolchain_needs_the_target_alone() {
    for (host, target) in [
        ("x86_64-pc-windows-gnu", "x86_64-pc-windows-msvc"),
        ("aarch64-pc-windows-gnullvm", "aarch64-pc-windows-msvc"),
    ] {
        let mut machine = arm64();
        rustc_of(&mut machine, host);
        let rustup = machine.rustup();
        let android = "aarch64-linux-android\nx86_64-linux-android";

        let installed = format!("{android}\n{host}\n");
        machine.answer(&rustup, &TARGET_LIST, 0, &installed, "");
        let missing = row(&machine, Check::MsvcTarget);
        assert_eq!(missing.found, format!("missing: {target}"));
        let add = format!("rustup target add --toolchain 1.101.0 {target}");
        assert_fails_with(&missing, &add);

        let installed = format!("{android}\n{host}\n{target}\n");
        machine.answer(&rustup, &TARGET_LIST, 0, &installed, "");
        let there = row(&machine, Check::MsvcTarget);
        assert_eq!(there.level, Level::Ok);
        assert_eq!(there.found, target);
        assert_eq!(there.fix, None);
    }
}

#[test]
fn another_processor_has_no_windows_app() {
    let mut machine = windows();
    rustc_of(&mut machine, "i686-pc-windows-msvc");
    let target = row(&machine, Check::MsvcTarget);
    assert_eq!(
        target.found,
        "the Rust toolchain is for a processor this version builds no Windows app for"
    );
    assert_fails_with(
        &target,
        "Use a rustup toolchain whose host is x86_64-pc-windows-msvc or aarch64-pc-windows-msvc",
    );
    for check in [Check::CppBuildTools, Check::WindowsSdk] {
        let found = "not checked: needs a toolchain for x86_64 or aarch64";
        assert_warns(&machine, check, found);
    }
}

#[test]
fn an_unread_host_leaves_three_rows_unchecked() {
    let mut machine = windows();
    let rustc = machine.rustc();
    machine.answer(&rustc, &["-vV"], 1, "", "");
    for check in [Check::MsvcTarget, Check::CppBuildTools, Check::WindowsSdk] {
        let found = "not checked: rustc -vV named no host";
        assert_warns(&machine, check, found);
    }
    assert_eq!(row(&machine, Check::WindowsVersion).level, Level::Ok);
}

#[test]
fn missing_build_tools_fail() {
    let mut none = windows();
    build_tools_answer(&mut none, X64_TOOLS, "");
    let mut gone = windows();
    gone.fake.remove(Path::new(VISUAL_STUDIO));
    let mut no_installer = windows();
    no_installer.fake.remove(&vswhere());
    for machine in [none, gone, no_installer] {
        let row = row(&machine, Check::CppBuildTools);
        assert_eq!(row.found, "not found");
        assert_fails_with(&row, BUILD_TOOLS_FIX);
    }
}

#[test]
fn a_failed_vswhere_warns() {
    let mut machine = windows();
    let [released, _, _] = tool_searches(X64_TOOLS);
    machine.answer(&vswhere(), &released, 87, "", "");
    let failed = "not checked: vswhere.exe failed";
    assert_warns(&machine, Check::CppBuildTools, failed);
}

/// The linker of a Visual Studio in `folder`, on an x64 PC, for `processor`.
fn linker(folder: &str, processor: &str) -> PathBuf {
    ["VC", "Tools", "MSVC", "14.29.30133", "bin", "HostX64"]
        .iter()
        .fold(PathBuf::from(folder), |path, name| path.join(name))
        .join(processor)
        .join("link.exe")
}

#[test]
fn a_preview_is_found_and_named() {
    let mut machine = windows();
    vswhere_answers(&mut machine, X64_TOOLS, ["", VISUAL_STUDIO, ""]);
    let row = row(&machine, Check::CppBuildTools);
    assert_eq!(row.level, Level::Ok);
    assert_eq!(row.found, "found, in a preview of Visual Studio");
}

#[test]
fn an_older_toolset_is_found_by_its_linker() {
    let other = r"C:\Program Files\Other Studio";
    let both = format!("{other}\r\n{VISUAL_STUDIO}");
    let mut machine = windows();
    vswhere_answers(&mut machine, X64_TOOLS, ["", "", &both]);
    // Neither has a linker for x64: one is no C++ Visual Studio, the other is for ARM64.
    machine.fake.folder(Path::new(other));
    machine.fake.executable(&linker(VISUAL_STUDIO, "arm64"));
    assert_fails_with(&row(&machine, Check::CppBuildTools), BUILD_TOOLS_FIX);
    machine.fake.executable(&linker(VISUAL_STUDIO, "x64"));
    let row = row(&machine, Check::CppBuildTools);
    assert_eq!(row.level, Level::Ok);
    assert_eq!(
        row.found,
        "found, an older toolset or an incomplete Visual Studio"
    );
}

#[test]
fn a_lost_letter_in_a_path_warns() {
    for lost in [r"D:\???\10\", "D:\\Pro\u{fffd}\\10\\"] {
        for (system, runtime) in [(lost, KITS_ROOT), (KITS_ROOT, lost)] {
            let mut machine = windows();
            sdk_roots(&mut machine, system, runtime);
            let found = "not checked: the Windows SDK's folder cannot be read";
            assert_warns(&machine, Check::WindowsSdk, found);
        }
        let mut machine = windows();
        build_tools_answer(&mut machine, X64_TOOLS, lost);
        let found = "not checked: Visual Studio's folder cannot be read";
        assert_warns(&machine, Check::CppBuildTools, found);
    }
}

#[test]
fn the_vswhere_line_uses_the_arm64_component() {
    // The fake answers the line with the ARM64 component, and panics on any other.
    let mut machine = arm64();
    assert_eq!(row(&machine, Check::CppBuildTools).level, Level::Ok);
    build_tools_answer(&mut machine, ARM64_TOOLS, "");
    assert_fails_with(
        &row(&machine, Check::CppBuildTools),
        "Install Visual Studio Build Tools with Desktop development with C++ and the MSVC Build \
         Tools for ARM64/ARM64EC (https://visualstudio.microsoft.com/downloads/), then open a \
         new terminal",
    );
}

const OTHER_SDK: &str = " is whole, but Rust links with another version, which lacks libraries \
                         for this processor";

/// rustc takes the newest SDK with the x64 library, whatever the processor.
#[test]
fn arm64_reads_the_arm64_lib_folder() {
    let mut machine = arm64();
    assert_eq!(row(&machine, Check::WindowsSdk).found, "10.0.26100");
    machine.fake.remove(&sdk_library("10.0.26100.0", "arm64"));
    let older = row(&machine, Check::WindowsSdk);
    assert_eq!(older.level, Level::Warn);
    assert_eq!(older.found, format!("10.0.19041{OTHER_SDK}"));
    assert_eq!(
        older.fix.as_deref(),
        Some(
            "Add the libraries for this processor to the newest Windows SDK with its installer, \
             or remove that version"
        )
    );
    machine.fake.remove(&sdk_library("10.0.19041.0", "arm64"));
    assert_eq!(row(&machine, Check::WindowsSdk).level, Level::Fail);
}

#[test]
fn an_sdk_needs_the_c_runtime() {
    let mut machine = windows();
    machine.fake.remove(&runtime_library("10.0.26100.0", "x64"));
    let older = row(&machine, Check::WindowsSdk);
    assert_eq!(older.found, format!("10.0.19041{OTHER_SDK}"));
    machine.fake.remove(&runtime_library("10.0.19041.0", "x64"));
    assert_fails_with(&row(&machine, Check::WindowsSdk), SDK_FIX);
}

#[test]
fn a_missing_sdk_fails() {
    let mut no_system = windows();
    registry(&mut no_system, &SDK_QUERY, &[]);
    let mut no_runtime = windows();
    registry(&mut no_runtime, &KITS_QUERY, &[]);
    let mut old = windows();
    for version in ["10.0.19041.0", "10.0.26100.0"] {
        old.fake.remove(&sdk_folder(version));
    }
    add_sdk(&mut old, "10.0.17134.0", "x64");
    for machine in [no_system, no_runtime, old] {
        let row = row(&machine, Check::WindowsSdk);
        assert_eq!(
            row.found,
            "no version from 10.0.17763 on with the libraries for this processor"
        );
        assert_fails_with(&row, SDK_FIX);
    }
}

#[test]
fn without_direct3d_an_app_draws_with_vulkan() {
    let mut machine = windows();
    machine.fake.remove(&system32("d3d11.dll"));
    let found = "d3d11.dll not found: an app draws with Vulkan on this PC";
    assert_warns(&machine, Check::Direct3D11, found);
}

#[test]
fn vulkan_is_looked_for_in_system32_only() {
    let mut machine = windows();
    machine.fake.remove(&system32("vulkan-1.dll"));
    machine.fake.remove(&system32("d3d11.dll"));
    for folder in [
        machine.tools_bin.clone(),
        PathBuf::from(r"C:\work"),
        PathBuf::from(r"C:\Windows"),
    ] {
        machine.fake.executable(&folder.join("vulkan-1.dll"));
    }
    assert_warns(
        &machine,
        Check::VulkanRuntime,
        "vulkan-1.dll not found, nor d3d11.dll: an app finds nothing to draw with",
    );
}

/// A PC whose GPU has no Vulkan driver is an ordinary one.
#[test]
fn with_direct3d_no_vulkan_is_needed() {
    let mut machine = without_drivers();
    machine.fake.remove(&system32("vulkan-1.dll"));
    for (check, found) in [
        (
            Check::VulkanRuntime,
            "not found, not needed: an app draws with Direct3D 11 first",
        ),
        (
            Check::VulkanDrivers,
            "none in the registry, not needed: an app draws with Direct3D 11 first",
        ),
    ] {
        let row = row(&machine, check);
        assert_eq!((row.level, row.found.as_str()), (Level::Ok, found));
    }
}

#[test]
fn driver_entries_are_counted_not_printed() {
    let mut machine = windows();
    let off = r"C:\secret\off.json    REG_DWORD    0x1";
    let on = r"C:\secret\on.json    REG_DWORD    0x0";
    registry(&mut machine, &DRIVERS_QUERY, &[off, on]);
    let list = r"VulkanDriverName    REG_MULTI_SZ    C:\secret\a.json\0C:\secret\b.json";
    registry(&mut machine, &device_query(COMPONENT_CLASS), &[list]);
    let report = machine.report(true);
    assert_eq!(report.row(Check::VulkanDrivers).found, "3 driver entries");
    assert!(!report.render().contains("secret"), "{}", report.render());
}

#[test]
fn a_driver_in_one_place_is_enough() {
    let device = r"VulkanDriverName    REG_SZ    C:\a.json";
    for (query, value) in [
        (&DRIVERS_QUERY[..], r"C:\a.json    REG_DWORD    0x0"),
        (&device_query(DISPLAY_CLASS)[..], device),
        (&device_query(COMPONENT_CLASS)[..], device),
    ] {
        let mut machine = without_drivers();
        registry(&mut machine, query, &[value]);
        let row = row(&machine, Check::VulkanDrivers);
        assert_eq!(row.level, Level::Ok, "{query:?}");
        assert_eq!(row.found, "1 driver entry", "{query:?}");
    }
}

#[test]
fn no_driver_in_any_place_warns() {
    let none = "none in the registry, so an app may find nothing to draw with; one from the \
                Microsoft Store is not looked for";
    let mut machine = without_drivers();
    machine.fake.remove(&system32("d3d11.dll"));
    assert_warns(&machine, Check::VulkanDrivers, none);
    // Turned off, and for 32-bit programs.
    let off = r"C:\off.json    REG_DWORD    0x1";
    registry(&mut machine, &DRIVERS_QUERY, &[off]);
    let wow = r"VulkanDriverNameWow    REG_SZ    C:\32.json";
    registry(&mut machine, &device_query(DISPLAY_CLASS), &[wow]);
    assert_warns(&machine, Check::VulkanDrivers, none);
}

#[test]
fn each_vk_variable_prints_its_name_only() {
    for name in [
        "VK_ICD_FILENAMES",
        "VK_DRIVER_FILES",
        "VK_ADD_DRIVER_FILES",
        "VK_LAYER_PATH",
        "VK_INSTANCE_LAYERS",
    ] {
        let mut machine = windows();
        machine.fake.variable(name, r"C:\secret");
        let found = format!(
            "{name} is set: an app that is not elevated may load Vulkan drivers or layers from a \
             place it names"
        );
        assert_warns(&machine, Check::VulkanVariables, &found);
        assert!(!machine.report(true).render().contains("secret"), "{name}");
    }
    let mut machine = windows();
    machine
        .fake
        .variable("VK_LAYER_PATH", r"C:\a")
        .variable("VK_DRIVER_FILES", r"C:\b");
    assert_warns(
        &machine,
        Check::VulkanVariables,
        "VK_DRIVER_FILES and VK_LAYER_PATH are set: an app that is not elevated may load Vulkan \
         drivers or layers from a place they name",
    );
}

#[test]
fn short_paths_warn() {
    for values in [&[][..], &["LongPathsEnabled    REG_DWORD    0x0"][..]] {
        let mut machine = windows();
        registry(&mut machine, &LONG_PATHS_QUERY, values);
        let found = "off; keep the app's folder short";
        assert_warns(&machine, Check::LongPaths, found);
    }
}

#[test]
fn a_missing_tar_warns() {
    let mut machine = windows();
    machine.fake.remove(&system32("tar.exe"));
    assert_warns(
        &machine,
        Check::ArchiveTool,
        "tar.exe not found; only the archive of a release build needs it",
    );
    assert!(machine.report(true).verdict().is_ok());
}

/// A Windows machine with no Vulkan driver in any of the places.
fn without_drivers() -> Machine {
    let mut machine = windows();
    registry(&mut machine, &DRIVERS_QUERY, &[]);
    for class in [DISPLAY_CLASS, COMPONENT_CLASS] {
        registry(&mut machine, &device_query(class), &[]);
    }
    machine
}

/// A machine where every Windows row that can fail or warn does, but for the MSVC target.
fn broken() -> Machine {
    let mut machine = without_drivers();
    registry(
        &mut machine,
        &BUILD_QUERY,
        &["CurrentBuildNumber    REG_SZ    17134"],
    );
    build_tools_answer(&mut machine, X64_TOOLS, "");
    registry(&mut machine, &SDK_QUERY, &[]);
    registry(&mut machine, &LONG_PATHS_QUERY, &[]);
    for name in ["d3d11.dll", "vulkan-1.dll", "tar.exe"] {
        machine.fake.remove(&system32(name));
    }
    machine
}

#[test]
fn fix_adds_the_msvc_target_only() {
    let mut machine = broken();
    let rustup = machine.rustup();
    let installed = "aarch64-linux-android\nx86_64-linux-android\n";
    machine.answer(&rustup, &TARGET_LIST, 0, installed, "");
    let add = [
        "target",
        "add",
        "--toolchain",
        "1.101.0",
        "x86_64-pc-windows-msvc",
    ];
    machine.answer(&rustup, &add, 0, "", "");
    let printed = fix(&mut machine);
    let listing = "in order:\n  rustup.exe target add --toolchain 1.101.0 \
                   x86_64-pc-windows-msvc\nRun these commands? [y/N] ";
    assert!(printed.contains(listing), "{printed}");
}

#[test]
fn fix_never_offers_build_tools() {
    let mut machine = broken();
    let printed = fix(&mut machine);
    assert!(
        printed.contains("nothing doctor --fix can install"),
        "{printed}"
    );
    for tool in ["winget.exe", "vs_installer.exe", "setup.exe"] {
        assert!(!programs(&machine).iter().any(|name| name == tool));
    }
}

#[test]
fn fix_never_writes_the_registry() {
    let mut machine = broken();
    fix(&mut machine);
    let runs = machine.fake.invocations();
    let registry_runs: Vec<_> = runs
        .iter()
        .filter(|run| run.program() == system32("reg.exe"))
        .collect();
    assert!(!registry_runs.is_empty());
    for run in registry_runs {
        assert_eq!(run.arguments()[0], "query");
    }
}
