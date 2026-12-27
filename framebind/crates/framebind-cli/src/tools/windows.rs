//! What the tool looks up on Windows for a desktop app: the system's own programs and libraries,
//! values of the registry, the C++ build tools and the Windows SDK.
//!
//! Each program runs from one fixed folder, never from `PATH`: `reg.exe` and `tar.exe` from
//! `%SystemRoot%\System32`, `vswhere.exe` from the Visual Studio Installer's folder. The registry is
//! only read (`reg.exe query`). A caller hands in how a program runs ([`Runner`]), so `doctor` and
//! a build share the lookups.
//!
//! Where the forms come from. `reg query`'s arguments and its exit codes (0, 1) are in Microsoft's
//! reference; the line it prints for a value (`    <name>    <type>    <data>`, a number as `0x1`)
//! is on no page of it, so the reader takes any blanks between the three. `vswhere.exe`'s folder,
//! its arguments and the component ids are in its wiki, its blog and Microsoft's list of components.
//! Where the Windows SDK is, and which of several is linked with, is what the crate
//! `find-msvc-tools` does, with which rustc finds the linker and its libraries (`get_sdk10_dir` and
//! `get_ucrt_dir` of its `src/find_tools.rs`, read at version 0.1.18). The places of the Vulkan
//! drivers are in Khronos' document of the loader, the ids of the two device classes in Microsoft's
//! list of them.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::{absolute_variable, runnable};
use crate::system::{Captured, System};

/// Runs a program with these arguments and captures what it prints; none when it cannot start.
pub(crate) type Runner<'a> = &'a dyn Fn(&Path, &[&str]) -> Option<Captured>;

/// The oldest Windows an app runs on, Windows 10 version 1809, and the oldest SDK it links with.
pub(crate) const MIN_WINDOWS_BUILD: u32 = 17_763;

const VERSION_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion";
/// Names the folder of the Windows SDK, for the system's own libraries.
const SDK_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Microsoft SDKs\Windows\v10.0";
/// Names it for the C runtime; the two are one folder on most machines.
const KITS_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots";
const VULKAN_DRIVERS_KEY: &str = r"HKLM\SOFTWARE\Khronos\Vulkan\Drivers";
/// The key of the device classes, each with a numbered key for every device that was installed.
const DEVICE_CLASSES_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Class";
/// The classes a Vulkan driver belongs to: the display adapters and the software components.
const DEVICE_CLASSES: [&str; 2] = [
    "{4d36e968-e325-11ce-bfc1-08002be10318}",
    "{5c4c3332-344d-483c-8739-259e934c9cc8}",
];
const DEVICE_DRIVER: &str = "VulkanDriverName";
const FILE_SYSTEM_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem";

/// The processor a Windows app is built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Processor {
    X64,
    Arm64,
}

impl Processor {
    /// The processor of the toolchain triple `host`, whatever its C runtime
    /// (`x86_64-pc-windows-gnu` too); none for one no app is built for.
    pub(crate) fn of_host(host: &str) -> Option<Self> {
        match host.split('-').next() {
            Some("x86_64") => Some(Self::X64),
            Some("aarch64") => Some(Self::Arm64),
            _ => None,
        }
    }

    /// The Rust target of an app for this processor, one of [`crate::pins::WINDOWS_TARGETS`].
    pub(crate) const fn target(self) -> &'static str {
        match self {
            Self::X64 => crate::pins::WINDOWS_TARGETS[0],
            Self::Arm64 => crate::pins::WINDOWS_TARGETS[1],
        }
    }

    /// The Visual Studio component that holds the linker and the C runtime for this processor.
    const fn component(self) -> &'static str {
        match self {
            Self::X64 => "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
            Self::Arm64 => "Microsoft.VisualStudio.Component.VC.Tools.ARM64",
        }
    }

    /// The folder of the Windows SDK's libraries, and of the linker, for this processor.
    const fn folder(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::Arm64 => "arm64",
        }
    }
}

/// What a lookup found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Lookup<T> {
    Found(T),
    Missing,
    /// The answer was not read; the sentence says why and holds no value.
    Unread(&'static str),
}

const NO_REGISTRY: &str = "not checked: reg.exe cannot be run";
const REGISTRY_REFUSED: &str =
    "not checked: reg.exe reads nothing here; a policy of this PC may forbid it";

/// File `name` in Windows' own `System32`.
pub(crate) fn system_file(system: &dyn System, name: &str) -> Option<PathBuf> {
    let file = absolute_variable(system, "SystemRoot")?
        .join("System32")
        .join(name);
    system.is_file(&file).then_some(file)
}

/// The registry, read through `reg.exe`.
///
/// `reg.exe` ends with the same code for a value that is not there and for a registry it may not
/// read, and its message is translated. So the registry is opened by reading a value every Windows
/// has, its build number: only after that does "not there" mean that.
pub(crate) struct Registry<'a> {
    program: PathBuf,
    run: Runner<'a>,
    build: u32,
}

impl<'a> Registry<'a> {
    /// The registry, or the sentence that says why nothing can be read from it.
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

    /// Whether programs may use paths past 260 characters; a value that is not there is off.
    pub(crate) fn long_paths(&self) -> Result<bool, &'static str> {
        let value = self.value(FILE_SYSTEM_KEY, "LongPathsEnabled", "REG_DWORD", &[])?;
        Ok(value.as_deref().and_then(number) == Some(1))
    }

    /// How many Vulkan drivers for 64-bit programs are listed, in the two places the Vulkan loader
    /// reads: the keys of the graphics devices and of their software components, where today's GPU
    /// drivers are, and Khronos' own key.
    ///
    /// A device's driver counts whether or not the device is in use, which the registry does not
    /// say. `VulkanDriverNameWow` beside it names a 32-bit driver, which no app can load.
    pub(crate) fn vulkan_drivers(&self) -> Result<usize, &'static str> {
        let listed = self.ask(&["query", VULKAN_DRIVERS_KEY])?.output_lines();
        let mut count = listed.iter().filter(|line| is_driver(line)).count();
        for class in DEVICE_CLASSES {
            let key = format!(r"{DEVICE_CLASSES_KEY}\{class}");
            // Some keys below a class are closed to the user, and `reg.exe` may then end with a
            // failure after the lines it could read, so its exit code is not looked at.
            let answer = self.ask(&["query", &key, "/s", "/v", DEVICE_DRIVER])?;
            count += answer
                .output_lines()
                .iter()
                .filter(|line| names_device_driver(line))
                .count();
        }
        Ok(count)
    }

    /// The folder that value `name` of `key` holds in the registry's 32-bit view, where the
    /// installers of Visual Studio and the SDK, 32-bit programs, write.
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

    /// The data of value `name` of type `kind` under `key`; none when it is not there.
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

    /// The whole answer of `reg.exe`, a failure's too.
    fn ask(&self, arguments: &[&str]) -> Result<Captured, &'static str> {
        (self.run)(&self.program, arguments).ok_or(NO_REGISTRY)
    }
}

/// Whether `line` gives a device's driver, one path or a list of them.
fn names_device_driver(line: &str) -> bool {
    ["REG_SZ", "REG_MULTI_SZ"]
        .iter()
        .any(|kind| data(line, DEVICE_DRIVER, kind).is_some())
}

/// Whether `line` is a driver that is on: the name of each value under Khronos' key is a driver
/// file's path and its number is 0; any other number turns the driver off.
fn is_driver(line: &str) -> bool {
    let mut words = line.split_whitespace().rev();
    words.next().and_then(number) == Some(0)
        && words.next() == Some("REG_DWORD")
        && words.next().is_some()
}

/// Which C++ build tools were found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolsKind {
    /// The newest ones of a released Visual Studio.
    Released,
    /// The newest ones of a preview.
    Preview,
    /// An older toolset, or one whose installation is not complete.
    Other,
}

/// The C++ build tools for one processor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuildTools {
    /// The folder of the Visual Studio, or of its Build Tools, that holds them.
    pub(crate) folder: PathBuf,
    pub(crate) kind: ToolsKind,
}

/// The C++ build tools for `processor`: those of a released Visual Studio, else of a preview, else
/// any installation that has a linker for it. rustc takes each of the three.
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
    // Visual Studio's installer brings it, so without it there is no Visual Studio.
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
        // It prints one folder in a line, and nothing when no installation fits.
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

/// Whether the Visual Studio in `folder` has a linker for `processor`, of any toolset and for any
/// processor it runs on: `VC\Tools\MSVC\<toolset>\bin\Host<processor>\<processor>\link.exe`.
fn has_linker(system: &dyn System, folder: &Path, processor: Processor) -> bool {
    let toolsets = folder.join("VC").join("Tools").join("MSVC");
    folders_in(system, &toolsets)
        .iter()
        .flat_map(|toolset| folders_in(system, &toolset.join("bin")))
        .any(|host| system.is_file(&host.join(processor.folder()).join("link.exe")))
}

/// The paths of what is in `folder`; none when it cannot be listed.
fn folders_in(system: &dyn System, folder: &Path) -> Vec<PathBuf> {
    system
        .list_dir(folder)
        .unwrap_or_default()
        .iter()
        .map(|name| folder.join(name))
        .collect()
}

/// The newest Windows SDK that is not older than [`MIN_WINDOWS_BUILD`] and has both the system's
/// libraries and the C runtime for one processor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowsSdk {
    /// The folder of the version's system libraries (`<root>\Lib\10.0.26100.0`).
    pub(crate) libraries: PathBuf,
    /// The folder of the same version of the C runtime, under the runtime's own root.
    pub(crate) runtime: PathBuf,
    /// The third number of its version (`26100`).
    pub(crate) build: u32,
    /// Whether rustc finds the libraries by itself. It chooses the version without a look at the
    /// processor's own libraries, so it may take another one, which lacks them.
    pub(crate) links: bool,
}

/// Looks for the SDK in the two folders its installer wrote in the registry, as rustc does.
pub(crate) fn windows_sdk(
    system: &dyn System,
    registry: &Registry<'_>,
    processor: Processor,
) -> Lookup<WindowsSdk> {
    let prompt = prompt_sdk(system);
    let root = match &prompt {
        Some((root, _)) => Lookup::Found(root.clone()),
        None => registry.folder(system, SDK_KEY, "InstallationFolder"),
    };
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
    // rustc's own choice: the last name in the order of text that has the x64 library, and the
    // last one with a folder of the C runtime.
    let chosen = prompt.map(|(_, version)| version).or_else(|| {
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

/// The root and the version of the SDK a developer prompt of Visual Studio names, which rustc
/// takes before it reads the registry.
fn prompt_sdk(system: &dyn System) -> Option<(PathBuf, OsString)> {
    let root = absolute_variable(system, "WindowsSdkDir")?;
    let version = system.var("WindowsSDKVersion")?;
    let version = version.to_str()?.trim_end_matches('\\');
    (!version.is_empty()).then(|| (root, version.into()))
}

/// The third and the fourth number of an SDK version folder (`10.0.<build>.<revision>`).
fn sdk_version(name: &str) -> Option<(u32, u32)> {
    let (build, revision) = name.strip_prefix("10.0.")?.split_once('.')?;
    Some((build.parse().ok()?, revision.parse().ok()?))
}

fn is_folder(system: &dyn System, path: &Path) -> bool {
    system.exists(path) && !system.is_file(path)
}

/// Whether `text` is an absolute path with no character lost. A program that writes in the console's
/// code page puts a `?` or a wrong byte for a letter that page lacks, and `?` is in no Windows
/// path but as the start of a long one (`\\?\`).
fn is_whole_path(system: &dyn System, text: &str) -> bool {
    let plain = text.strip_prefix(r"\\?\").unwrap_or(text);
    !plain.contains(['?', char::REPLACEMENT_CHARACTER])
        && super::is_absolute_entry(system.os(), text)
}

/// The data in a `line` of a query that holds value `name` of type `kind`.
fn data<'a>(line: &'a str, name: &str, kind: &str) -> Option<&'a str> {
    let data = word(word(line, name)?, kind)?.trim();
    (!data.is_empty()).then_some(data)
}

/// What follows `wanted` in `text`, when it is the whole first word there.
fn word<'a>(text: &'a str, wanted: &str) -> Option<&'a str> {
    text.trim_start()
        .strip_prefix(wanted)
        .filter(|rest| rest.starts_with(char::is_whitespace))
}

/// A `REG_DWORD` as `reg.exe` prints it (`0x1`).
fn number(text: &str) -> Option<u32> {
    u32::from_str_radix(text.strip_prefix("0x")?, 16).ok()
}
