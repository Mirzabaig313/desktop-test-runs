//! Looks up what a desktop app needs on Windows: system files, registry values, the C++ build tools
//! and the Windows SDK.
//!
//! Programs run from fixed folders, never from `PATH`. The registry is only read.
//!
//! The SDK is chosen as in the crate `find-msvc-tools`, with which rustc finds its linker and
//! libraries (`get_sdk10_dir` and `get_ucrt_dir` in `src/find_tools.rs`, version 0.1.18).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::{absolute_variable, runnable};
use crate::system::{Captured, System};

/// Runs a program and captures its output. `None` when it cannot start.
pub(crate) type Runner<'a> = &'a dyn Fn(&Path, &[&str]) -> Option<Captured>;

/// Windows 10 version 1809: the oldest system an app runs on, and the oldest SDK it links with.
pub(crate) const MIN_WINDOWS_BUILD: u32 = 17_763;

const VERSION_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion";
/// Holds the folder of the SDK's system libraries.
const SDK_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Microsoft SDKs\Windows\v10.0";
/// Holds the folder of the C runtime, usually the same one.
const KITS_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots";
const VULKAN_DRIVERS_KEY: &str = r"HKLM\SOFTWARE\Khronos\Vulkan\Drivers";
/// Has a numbered key for every device that was ever installed.
const DEVICE_CLASSES_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Class";
/// The device classes of display adapters and of software components.
const DEVICE_CLASSES: [&str; 2] = [
    "{4d36e968-e325-11ce-bfc1-08002be10318}",
    "{5c4c3332-344d-483c-8739-259e934c9cc8}",
];
const DEVICE_DRIVER: &str = "VulkanDriverName";
const FILE_SYSTEM_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Processor {
    X64,
    Arm64,
}

impl Processor {
    /// `None` when no app is built for the processor of triple `host`.
    pub(crate) fn of_host(host: &str) -> Option<Self> {
        match host.split('-').next() {
            Some("x86_64") => Some(Self::X64),
            Some("aarch64") => Some(Self::Arm64),
            _ => None,
        }
    }

    /// One of [`crate::pins::WINDOWS_TARGETS`].
    pub(crate) const fn target(self) -> &'static str {
        match self {
            Self::X64 => crate::pins::WINDOWS_TARGETS[0],
            Self::Arm64 => crate::pins::WINDOWS_TARGETS[1],
        }
    }

    /// The Visual Studio component with the linker and the C runtime.
    const fn component(self) -> &'static str {
        match self {
            Self::X64 => "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
            Self::Arm64 => "Microsoft.VisualStudio.Component.VC.Tools.ARM64",
        }
    }

    /// The name of the processor's folder in the SDK and in the toolset.
    const fn folder(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::Arm64 => "arm64",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Lookup<T> {
    Found(T),
    Missing,
    /// The answer could not be read. Holds the sentence that says why.
    Unread(&'static str),
}

const NO_REGISTRY: &str = "not checked: reg.exe cannot be run";
const REGISTRY_REFUSED: &str =
    "not checked: reg.exe reads nothing here; a policy of this PC may forbid it";

/// File `name` in `System32`.
pub(crate) fn system_file(system: &dyn System, name: &str) -> Option<PathBuf> {
    let file = absolute_variable(system, "SystemRoot")?
        .join("System32")
        .join(name);
    system.is_file(&file).then_some(file)
}

/// The registry, read through `reg.exe`.
///
/// `reg.exe` exits with the same code for a missing value and for a registry it may not read, and
/// its message is translated. [`Registry::open`] therefore reads a value every Windows has. After
/// that, a failure means a missing value.
pub(crate) struct Registry<'a> {
    program: PathBuf,
    run: Runner<'a>,
    build: u32,
}

impl<'a> Registry<'a> {
    /// The error is the sentence that says why nothing can be read.
    pub(crate) fn open(system: &dyn System, run: Runner<'a>) -> Result<Self, &'static str> {
        let mut registry = Self {
            program: system_file(system, "reg.exe").ok_or(NO_REGISTRY)?,
            run,
            build: 0,
        };
        registry.build = registry
            .value(VERSION_KEY, "CurrentBuildNumber", "REG_SZ", &[])?
            .and_then(|build| build.parse().ok())
            .ok_or(REGISTRY_REFUSED)?;
        Ok(registry)
    }

    /// The build number of this Windows.
    pub(crate) const fn windows_build(&self) -> u32 {
        self.build
    }

    /// Whether programs may use paths over 260 characters. A missing value means no.
    pub(crate) fn long_paths(&self) -> Result<bool, &'static str> {
        let value = self.value(FILE_SYSTEM_KEY, "LongPathsEnabled", "REG_DWORD", &[])?;
        Ok(value.as_deref().and_then(number) == Some(1))
    }

    /// How many 64-bit Vulkan drivers are installed, from the two places the Vulkan loader reads:
    /// the device classes and Khronos' own key.
    ///
    /// The registry does not say whether a device is in use, so every one counts.
    pub(crate) fn vulkan_drivers(&self) -> Result<usize, &'static str> {
        let listed = self.ask(&["query", VULKAN_DRIVERS_KEY])?.output_lines();
        let mut count = listed.iter().filter(|line| is_driver(line)).count();
        for class in DEVICE_CLASSES {
            let key = format!(r"{DEVICE_CLASSES_KEY}\{class}");
            // The exit code is not checked: some keys of a class are closed to the user, and
            // `reg.exe` may fail after printing the others.
            let answer = self.ask(&["query", &key, "/s", "/v", DEVICE_DRIVER])?;
            count += answer
                .output_lines()
                .iter()
                .filter(|line| names_device_driver(line))
                .count();
        }
        Ok(count)
    }

    /// A folder from the 32-bit view of the registry, where the installers of Visual Studio and the
    /// SDK write.
    fn folder(&self, system: &dyn System, key: &str, name: &str) -> Lookup<PathBuf> {
        match self.value(key, name, "REG_SZ", &["/reg:32"]) {
            Err(why) => Lookup::Unread(why),
            Ok(None) => Lookup::Missing,
            Ok(Some(folder)) if is_whole_path(system, &folder) => {
                Lookup::Found(PathBuf::from(folder))
            }
            Ok(Some(_)) => Lookup::Unread("not checked: the Windows SDK's folder cannot be read"),
        }
    }

    /// The data of a value, or `None` when it is not there.
    fn value(
        &self,
        key: &str,
        name: &str,
        kind: &str,
        view: &[&str],
    ) -> Result<Option<String>, &'static str> {
        let arguments = [&["query", key, "/v", name], view].concat();
        let answer = self.ask(&arguments)?;
        if !answer.status.succeeded() {
            return Ok(None);
        }
        Ok(answer
            .output_lines()
            .iter()
            .find_map(|line| data(line, name, kind).map(str::to_owned)))
    }

    /// The answer of `reg.exe`, also when it failed.
    fn ask(&self, arguments: &[&str]) -> Result<Captured, &'static str> {
        (self.run)(&self.program, arguments).ok_or(NO_REGISTRY)
    }
}

/// Whether `line` names a device's driver, as one path or as a list.
fn names_device_driver(line: &str) -> bool {
    ["REG_SZ", "REG_MULTI_SZ"]
        .iter()
        .any(|kind| data(line, DEVICE_DRIVER, kind).is_some())
}

/// Whether `line` is a driver that is on: the value's name is the driver's path, and its number is
/// 0.
fn is_driver(line: &str) -> bool {
    let mut words = line.split_whitespace().rev();
    words.next().and_then(number) == Some(0)
        && words.next() == Some("REG_DWORD")
        && words.next().is_some()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolsKind {
    /// The newest ones of a released Visual Studio.
    Released,
    /// The newest ones of a preview.
    Preview,
    /// An older toolset, or an incomplete installation.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuildTools {
    /// The folder of Visual Studio or its Build Tools.
    pub(crate) folder: PathBuf,
    pub(crate) kind: ToolsKind,
}

/// The C++ build tools for `processor`: a released Visual Studio, else a preview, else anything
/// with a linker for it. rustc takes each of the three.
pub(crate) fn build_tools(
    system: &dyn System,
    run: Runner<'_>,
    processor: Processor,
) -> Lookup<BuildTools> {
    let Some(program_files) = absolute_variable(system, "ProgramFiles(x86)") else {
        return Lookup::Unread("not checked: ProgramFiles(x86) names no folder");
    };
    let vswhere = program_files
        .join("Microsoft Visual Studio")
        .join("Installer")
        .join("vswhere.exe");
    // Visual Studio's installer brings `vswhere.exe`.
    let Some(vswhere) = runnable(system, vswhere) else {
        return Lookup::Missing;
    };
    let newest = ["-latest", "-requires", processor.component()];
    let searches = [
        (ToolsKind::Released, newest.to_vec()),
        (ToolsKind::Preview, [&["-prerelease"], &newest[..]].concat()),
        (ToolsKind::Other, vec!["-prerelease", "-all"]),
    ];
    for (kind, search) in searches {
        let common = ["-products", "*", "-property", "installationPath", "-utf8"];
        let arguments = [&search[..], &common].concat();
        let Some(answer) = run(&vswhere, &arguments).filter(|answer| answer.status.succeeded())
        else {
            return Lookup::Unread("not checked: vswhere.exe failed");
        };
        // One folder per line, and nothing when no installation fits.
        for line in answer.output_lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if !is_whole_path(system, line) {
                return Lookup::Unread("not checked: Visual Studio's folder cannot be read");
            }
            let folder = PathBuf::from(line);
            let fits = match kind {
                ToolsKind::Released | ToolsKind::Preview => is_folder(system, &folder),
                ToolsKind::Other => has_linker(system, &folder, processor),
            };
            if fits {
                return Lookup::Found(BuildTools { folder, kind });
            }
        }
    }
    Lookup::Missing
}

/// Looks for `VC\Tools\MSVC\<toolset>\bin\Host<processor>\<processor>\link.exe` in any toolset.
fn has_linker(system: &dyn System, folder: &Path, processor: Processor) -> bool {
    let toolsets = folder.join("VC").join("Tools").join("MSVC");
    folders_in(system, &toolsets)
        .iter()
        .flat_map(|toolset| folders_in(system, &toolset.join("bin")))
        .any(|host| system.is_file(&host.join(processor.folder()).join("link.exe")))
}

/// Empty when the folder cannot be listed.
fn folders_in(system: &dyn System, folder: &Path) -> Vec<PathBuf> {
    system
        .list_dir(folder)
        .unwrap_or_default()
        .iter()
        .map(|name| folder.join(name))
        .collect()
}

/// The newest Windows SDK that has the system libraries and the C runtime for one processor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowsSdk {
    /// The system libraries of its version, `<root>\Lib\10.0.26100.0`.
    pub(crate) libraries: PathBuf,
    /// The C runtime of the same version.
    pub(crate) runtime: PathBuf,
    /// The third number of its version, 26100.
    pub(crate) build: u32,
    /// Whether rustc links with it. rustc looks only for the x64 libraries, so it may choose a
    /// version that lacks those of another processor.
    pub(crate) links: bool,
}

/// Finds the SDK as rustc does, in the folders its installer wrote to the registry.
pub(crate) fn windows_sdk(
    system: &dyn System,
    registry: &Registry<'_>,
    processor: Processor,
) -> Lookup<WindowsSdk> {
    let root = sdk_root(system, registry);
    let runtime_root = registry.folder(system, KITS_KEY, "KitsRoot10");
    let (libraries, runtimes) = match (root, runtime_root) {
        (Lookup::Unread(why), _) | (_, Lookup::Unread(why)) => return Lookup::Unread(why),
        (Lookup::Found(root), Lookup::Found(runtime)) => (root.join("Lib"), runtime.join("Lib")),
        (Lookup::Missing, _) | (_, Lookup::Missing) => return Lookup::Missing,
    };
    let has_system = |version: &OsStr, folder: &str| {
        let library = libraries.join(version).join("um").join(folder);
        system.is_file(&library.join("kernel32.lib"))
    };
    let has_runtime = |version: &OsStr| {
        let library = runtimes.join(version).join("ucrt").join(processor.folder());
        system.is_file(&library.join("libucrt.lib"))
    };
    let names = system.list_dir(&libraries).unwrap_or_default();
    let newest = names
        .iter()
        .filter_map(|name| Some((sdk_version(name.to_str()?)?, name)))
        .filter(|((build, _), name)| {
            *build >= MIN_WINDOWS_BUILD && has_system(name, processor.folder()) && has_runtime(name)
        })
        .max_by_key(|(version, _)| *version);
    let Some(((build, _), name)) = newest else {
        return Lookup::Missing;
    };
    // What rustc chooses: the last name in text order that has the x64 library, and the last with a
    // folder of the C runtime.
    let chosen = prompt_sdk(system).map(|(_, version)| version).or_else(|| {
        let with_x64 = names.iter().filter(|name| has_system(name, "x64"));
        with_x64.max().cloned()
    });
    let chosen_runtime = system
        .list_dir(&runtimes)
        .unwrap_or_default()
        .into_iter()
        .filter(|name| name.to_string_lossy().starts_with("10."))
        .filter(|name| is_folder(system, &runtimes.join(name).join("ucrt")))
        .max();
    let links = chosen.is_some_and(|name| has_system(&name, processor.folder()))
        && chosen_runtime.is_some_and(|name| has_runtime(&name));
    Lookup::Found(WindowsSdk {
        libraries: libraries.join(name),
        runtime: runtimes.join(name),
        build,
        links,
    })
}

/// `signtool.exe` of the newest Windows SDK that has it for `processor`.
///
/// It is a part of the SDK that can be left out, so its version may not be that of [`windows_sdk`].
pub(crate) fn signtool(
    system: &dyn System,
    registry: &Registry<'_>,
    processor: Processor,
) -> Lookup<PathBuf> {
    let programs = match sdk_root(system, registry) {
        Lookup::Found(root) => root.join("bin"),
        Lookup::Missing => return Lookup::Missing,
        Lookup::Unread(why) => return Lookup::Unread(why),
    };
    system
        .list_dir(&programs)
        .unwrap_or_default()
        .iter()
        .filter_map(|name| Some((sdk_version(name.to_str()?)?, name)))
        .filter_map(|(version, name)| {
            let folder = programs.join(name).join(processor.folder());
            Some((version, runnable(system, folder.join("signtool.exe"))?))
        })
        .max_by_key(|(version, _)| *version)
        .map_or(Lookup::Missing, |(_, program)| Lookup::Found(program))
}

/// The folder of the Windows SDK: the one a developer prompt names, else the installed one.
fn sdk_root(system: &dyn System, registry: &Registry<'_>) -> Lookup<PathBuf> {
    match prompt_sdk(system) {
        Some((root, _)) => Lookup::Found(root),
        None => registry.folder(system, SDK_KEY, "InstallationFolder"),
    }
}

/// The SDK a Visual Studio developer prompt names. rustc takes it before it reads the registry.
fn prompt_sdk(system: &dyn System) -> Option<(PathBuf, OsString)> {
    let root = absolute_variable(system, "WindowsSdkDir")?;
    let version = system.var("WindowsSDKVersion")?;
    let version = version.to_str()?.trim_end_matches('\\');
    (!version.is_empty()).then(|| (root, version.into()))
}

/// `<build>` and `<revision>` of `10.0.<build>.<revision>`.
fn sdk_version(name: &str) -> Option<(u32, u32)> {
    let (build, revision) = name.strip_prefix("10.0.")?.split_once('.')?;
    Some((build.parse().ok()?, revision.parse().ok()?))
}

fn is_folder(system: &dyn System, path: &Path) -> bool {
    system.exists(path) && !system.is_file(path)
}

/// Whether `text` is an absolute path that lost no character. A program that writes in the
/// console's code page prints `?` for a letter the page lacks.
fn is_whole_path(system: &dyn System, text: &str) -> bool {
    let plain = text.strip_prefix(r"\\?\").unwrap_or(text);
    !plain.contains(['?', char::REPLACEMENT_CHARACTER])
        && super::is_absolute_entry(system.os(), text)
}

/// The data of value `name` with type `kind` in a line of `reg query`.
fn data<'a>(line: &'a str, name: &str, kind: &str) -> Option<&'a str> {
    let data = word(word(line, name)?, kind)?.trim();
    (!data.is_empty()).then_some(data)
}

/// What follows `wanted`, when that is the first word of `text`.
fn word<'a>(text: &'a str, wanted: &str) -> Option<&'a str> {
    text.trim_start()
        .strip_prefix(wanted)
        .filter(|rest| rest.starts_with(char::is_whitespace))
}

/// A `REG_DWORD` as `reg.exe` prints it, such as `0x1`.
fn number(text: &str) -> Option<u32> {
    u32::from_str_radix(text.strip_prefix("0x")?, 16).ok()
}
