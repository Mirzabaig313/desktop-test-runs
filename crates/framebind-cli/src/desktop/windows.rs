//! `build windows`: the program alone in `target/desktop/windows/<debug|release>/` of the app, and for
//! a release a `.zip` of that folder beside it.
//!
//! Before cargo builds, the tool looks for what the build needs of Microsoft's (`tools::windows`, the
//! lookups of `doctor`) and writes the resource file the desktop crate's `build.rs` links in: the icon,
//! the version information and the manifest ([`resources`]).
//!
//! The program is checked where it ships, by the tool's own PE reader. It loads the DLLs it names from
//! Windows' own folder only (the load flag), needs none of Microsoft's C runtime and none by a path. One
//! that is not of [`WINDOWS_SYSTEM_DLLS`] warns, and fails when this PC's `System32` lacks it. A
//! delay-loaded DLL fails: the flag is documented for ordinary imports only. A library the app loads as
//! it runs is out of a check's reach; the host names Windows' folder for its own.
//!
//! The tool installs nothing and signs nothing.

use std::path::Path;

use super::resources::{self, MAX_ICON_BYTES, ResourceError, Resources};
use super::route::{
    Built, CargoBuild, DesktopApp, OutFolder, Request, find_app, program_name, rename_when_free,
};
use super::ship::{Archive, Parts, Shipment, packs, run_tar, unread};
use crate::binary::pe::{
    self, LOAD_LIBRARY_SEARCH_SYSTEM32, PeImage, PeMachine, SUBSYSTEM_WINDOWS,
};
use crate::binary::{BinaryFile, MAX_PIECE_BYTES};
use crate::cargo_report::Package;
use crate::exit::Failure;
use crate::pins::WINDOWS_SYSTEM_DLLS;
use crate::project::is_windows_device_name;
use crate::project::targets::check_installed;
use crate::system::{Invocation, Os, System, announce};
use crate::tools::windows::{self, Lookup, MIN_WINDOWS_BUILD, Processor, Registry};

/// The sentence of a Windows route on another system.
const NEEDS_WINDOWS: &str =
    "Windows apps build on a Windows machine; the guide's desktop section says why";

/// The variable the desktop crate's `build.rs` reads the resource file's path from.
const RESOURCES_VARIABLE: &str = "FRAMEBIND_WINDOWS_RESOURCES";

/// The feature that leaves the window in screen captures (`framebind-windows`, passed on by
/// `framebind-desktop`).
const SCREENSHOTS_FEATURE: &str = "framebind-desktop/allow-screenshots";

/// The icon's name beside the desktop crate's `Cargo.toml`.
const ICON_FILE: &str = "icon.ico";

/// The DLL every Windows program needs, so a list without it was not read whole.
const KERNEL: &str = "kernel32.dll";

/// What `link.exe` reads beside its command line.
const LINKER_VARIABLES: [&str; 2] = ["LINK", "_LINK_"];

/// The DLLs of Microsoft's C and C++ runtime that are named without a version, by their start.
const UNIVERSAL_RUNTIMES: [&str; 2] = ["ucrtbase", "api-ms-win-crt-"];

/// Those with a version behind this start, such as `vcruntime140_1.dll`.
const VERSIONED_RUNTIMES: [&str; 9] = [
    "vcruntime",
    "msvcp",
    "msvcr",
    "concrt",
    "vcomp",
    "vccorlib",
    "mfc",
    "mfcm",
    "atl",
];

/// The oldest version Visual Studio's Redistributable brings: `mfc42.dll` and `msvcp60.dll` are a part
/// of Windows itself.
const MIN_REDISTRIBUTABLE_VERSION: u32 = 70;

/// How the names of Windows' API sets start, which the loader maps to DLLs and which are no files.
const API_SETS: [&str; 2] = ["api-ms-win-", "ext-ms-"];

/// Builds the app and prints where it is.
pub(super) fn build(request: &Request<'_>) -> Result<Built, Failure> {
    let system = request.system;
    if system.os() != Os::Windows {
        return Err(Failure::setup(NEEDS_WINDOWS));
    }
    let app = find_app(system, "windows", |platforms| platforms.windows)?;
    let tar = if packs(request) {
        let tar = windows::system_file(system, "tar.exe").ok_or_else(|| {
            Failure::setup("tar.exe is not in Windows' System32, and a release build packs with it")
        })?;
        Some(tar)
    } else {
        None
    };
    let processor = processor(&app, request)?;
    check_tools(&app, request, processor)?;
    let target = processor.target();
    app.ready(request, target)?;
    let package = app.package(request)?;
    let stem = one_program(&package)?;
    let resources = write_resources(&app, request, &package, stem)?;
    if request.options.allow_screenshots {
        request.say(
            "Screen captures show this build's window, for local tests; a release build never allows \
             it",
        )?;
    }
    let built = app.cargo_program(
        request,
        &CargoBuild {
            triple: target,
            variable: Some((RESOURCES_VARIABLE, &resources)),
            linker_variables: &LINKER_VARIABLES,
            feature: request
                .options
                .allow_screenshots
                .then_some(SCREENSHOTS_FEATURE),
        },
    )?;
    let name = program_name(&built.path)?;
    if name.strip_suffix(".exe") != Some(stem) {
        return Err(Failure::step_failed(
            "cargo built another program than the desktop crate's one",
        ));
    }
    let (machine, processor_name) = match processor {
        Processor::X64 => (PeMachine::X86_64, "x86_64"),
        Processor::Arm64 => (PeMachine::Aarch64, "aarch64"),
    };
    let archive = tar.map(|tar| {
        let name = format!("{stem}-{}-windows-{processor_name}", built.version);
        let file = format!("{name}.zip");
        Archive { tar, name, file }
    });
    let profile = request.profile();
    let shipment = Shipment {
        request,
        app: &app,
        built: &built,
        name,
        place: app
            .folder
            .join("target")
            .join("desktop")
            .join("windows")
            .join(profile),
        shown: format!("target/desktop/windows/{profile}"),
        archive,
    };
    let program = shipment.ship(&WindowsParts { request, machine })?;
    Ok(Built {
        program,
        folder: app.folder,
    })
}

/// The processor of the app's Rust toolchain, which is the one the app is built for, with the MSVC
/// target for it installed. A toolchain whose own triple is that target has it.
fn processor(app: &DesktopApp, request: &Request<'_>) -> Result<Processor, Failure> {
    let host = app.host_triple(request)?;
    let processor = Processor::of_host(&host).ok_or_else(|| {
        Failure::setup(
            "the app's Rust toolchain is not one for x86_64 or aarch64, the two a Windows app is \
             built for; framebind doctor names what to install",
        )
    })?;
    let target = processor.target();
    if host != target {
        check_installed(
            request.system,
            &|run| announce(run, request.verbose),
            &app.workspace(),
            &[target],
        )?;
    }
    Ok(processor)
}

/// Refuses a machine that has not Microsoft's linker or libraries, so the reason comes before
/// minutes of compiling. An answer that was not read refuses nothing: the linker's own error follows.
fn check_tools(
    app: &DesktopApp,
    request: &Request<'_>,
    processor: Processor,
) -> Result<(), Failure> {
    let system = request.system;
    let run = |program: &Path, words: &[&str]| {
        let invocation = Invocation::new(program, &app.folder).args(words.iter().copied());
        announce(&invocation, request.verbose);
        system.run(&invocation).ok()
    };
    if windows::build_tools(system, &run, processor) == Lookup::Missing {
        return Err(Failure::setup(
            "Microsoft's C++ build tools are not found; framebind doctor names what to install",
        ));
    }
    let Ok(registry) = Registry::open(system, &run) else {
        return Ok(());
    };
    match windows::windows_sdk(system, &registry, processor) {
        Lookup::Missing => Err(Failure::setup(format!(
            "no Windows SDK from 10.0.{MIN_WINDOWS_BUILD} on has the libraries for this processor; \
             framebind doctor names what to install"
        ))),
        Lookup::Found(sdk) if !sdk.links => {
            request.warn(
                "note: Rust links with another Windows SDK than the one that has every library for \
                 this processor; if the build cannot find a .lib file, framebind doctor says what to \
                 do",
            );
            Ok(())
        }
        Lookup::Found(_) | Lookup::Unread(_) => Ok(()),
    }
}

/// The name of the package's one program, one a Windows file can have.
fn one_program(package: &Package) -> Result<&str, Failure> {
    let name = match package.programs.as_slice() {
        [name] => program_name(Path::new(name))?,
        [] => {
            return Err(Failure::step_failed(
                "desktop.crate must name a package with one program, and this one has none",
            ));
        }
        _ => {
            return Err(Failure::step_failed(
                "the desktop crate has more than one program; an app ships one",
            ));
        }
    };
    if is_windows_device_name(name) {
        return Err(Failure::setup(
            "the program's name is one Windows keeps for a device (con, prn, aux, nul, com0 to com9, \
             lpt0 to lpt9); change it in the desktop crate's Cargo.toml",
        ));
    }
    Ok(name)
}

/// Writes the resource file of the program `stem` and returns its path, one place for every build of
/// the app: cargo links again when the path or the file's time changes. So a file that would hold the
/// same bytes is left alone, and a new one is put in place whole, as another build may read it.
fn write_resources(
    app: &DesktopApp,
    request: &Request<'_>,
    package: &Package,
    stem: &str,
) -> Result<std::path::PathBuf, Failure> {
    let system = request.system;
    let icon = read_icon(request, package)?;
    let bytes = resources::write(&Resources {
        icon: &icon,
        title: &app.settings.title,
        exe_name: stem,
        version: &package.version,
    })
    .map_err(refused)?;
    let folder = app.folder.join("target").join("desktop").join("windows");
    let place = folder.join(format!("{stem}.res"));
    if holds(system, &place, &bytes) {
        return Ok(place);
    }
    let unwritable =
        || Failure::step_failed("the resource file cannot be written into target/desktop/windows");
    system.create_dir_all(&folder).map_err(|_| unwritable())?;
    let work = system.make_work_folder(&place).map_err(|_| unwritable())?;
    let new = work.join("new.res");
    let written = system
        .write_new(&new, &bytes)
        .and_then(|()| rename_when_free(system, &new, &place));
    drop(system.remove_dir_all(&work));
    written.map_err(|_| unwritable())?;
    Ok(place)
}

/// Whether the file at `place` holds exactly `bytes`, which can be more than one read of the port.
fn holds(system: &dyn System, place: &Path, bytes: &[u8]) -> bool {
    let length = u64::try_from(bytes.len()).ok();
    if system.file_size(place).ok() != length {
        return false;
    }
    let mut offset = 0;
    bytes.chunks(MAX_PIECE_BYTES).all(|piece| {
        let read = system.read_at(place, offset, piece.len());
        offset += u64::try_from(piece.len()).unwrap_or(u64::MAX);
        read.is_ok_and(|read| read == piece)
    })
}

fn refused(error: ResourceError) -> Failure {
    Failure::setup(error.to_string())
}

/// The bytes of the desktop crate's `icon.ico`. A link is not followed, as for the Linux icon.
fn read_icon(request: &Request<'_>, package: &Package) -> Result<Vec<u8>, Failure> {
    let system = request.system;
    let icon = package.manifest.with_file_name(ICON_FILE);
    if !system.is_file(&icon) {
        return Err(Failure::setup(
            "the desktop crate has no icon.ico beside its Cargo.toml; framebind create writes one \
             for an app with windows",
        ));
    }
    let unreadable =
        |_| Failure::setup("the desktop crate's icon.ico cannot be read (a link is not followed)");
    let size = system.file_size(&icon).map_err(unreadable)?;
    let size = usize::try_from(size)
        .ok()
        .filter(|size| *size <= MAX_ICON_BYTES)
        .ok_or_else(|| refused(ResourceError::Icon("is larger than 1 MiB")))?;
    system.read_at(&icon, 0, size).map_err(unreadable)
}

struct WindowsParts<'a> {
    request: &'a Request<'a>,
    machine: PeMachine,
}

impl Parts for WindowsParts<'_> {
    fn check(&self, program: &Path) -> Result<Option<String>, Failure> {
        let image = BinaryFile::open(self.request.system, program)
            .and_then(|file| pe::read(&file, self.machine))
            .map_err(unread)?;
        let system = self.request.system;
        let is_here = |name: &str| windows::system_file(system, name).is_some();
        for warning in check_dlls(&image, &is_here).map_err(Failure::step_failed)? {
            self.request.warn(&warning);
        }
        check_link(&image, self.request.is_release()).map_err(Failure::step_failed)?;
        Ok(None)
    }

    /// Windows' own `tar.exe` (libarchive) writes a zip for a name that ends in `.zip` when it is given
    /// `-a`, and cannot rename what it packs: the folder has the archive's name meanwhile. The user
    /// and group are written as 0, and `TAR_WRITER_OPTIONS` of the developer's shell does not reach it.
    fn pack(&self, tar: &Path, out: &OutFolder<'_>, name: &str, file: &str) -> Result<(), Failure> {
        let system = self.request.system;
        let packed = out.work.join(name);
        rename_when_free(system, &out.path, &packed).map_err(|_| out.unwritable())?;
        let invocation = Invocation::new(tar, &out.work)
            .remove("TAR_WRITER_OPTIONS")
            .without_input()
            .args(["-a", "-c", "--uid", "0", "--gid", "0", "-f", file, name]);
        if !run_tar(self.request, &invocation) {
            return Err(Failure::step_failed(
                "tar.exe could not pack the release; its error is above",
            ));
        }
        rename_when_free(system, &packed, &out.path).map_err(|_| out.unwritable())
    }
}

/// Whether `name` is a DLL of Microsoft's C or C++ runtime, or one that comes with it.
fn is_c_runtime(name: &str) -> bool {
    let is_versioned = |start: &&str| {
        let Some(rest) = name.strip_prefix(*start) else {
            return false;
        };
        let end = rest.find(|character: char| !character.is_ascii_digit());
        let version = rest[..end.unwrap_or(rest.len())].parse::<u32>();
        version.is_ok_and(|version| version >= MIN_REDISTRIBUTABLE_VERSION)
    };
    UNIVERSAL_RUNTIMES.iter().any(|start| name.starts_with(start))
        // `msvcp110_win.dll` is Windows' own.
        || !name.ends_with("_win.dll") && VERSIONED_RUNTIMES.iter().any(is_versioned)
}

/// Whether the DLLs the program names are there on another PC and come from Windows' own folder: a
/// warning for each this tool does not know, or the sentence of the first thing that is wrong.
/// `is_here` is whether this PC's `System32` has a file. A name read from the program is printable ASCII
/// (`binary`), so it is printed.
fn check_dlls(image: &PeImage, is_here: &dyn Fn(&str) -> bool) -> Result<Vec<String>, String> {
    if let Some(late) = image.delay_imports.first() {
        return Err(format!(
            "the program delay-loads {late}, and the flag that keeps a DLL beside the program from \
             loading is documented for ordinary imports only; take the linker argument /DELAYLOAD out of \
             the build script or .cargo/config.toml"
        ));
    }
    let imports = &image.imports;
    if let Some(path) = imports.iter().find(|name| name.contains(['\\', '/', ':'])) {
        return Err(format!(
            "the program names the DLL {path} by a path, so it is not looked for in Windows' own folder; \
             link the library by its name alone, or into the program"
        ));
    }
    if let Some(runtime) = imports.iter().find(|name| is_c_runtime(name)) {
        return Err(format!(
            "the program needs {runtime}, a part of Microsoft's C and C++ runtime, which it should carry \
             inside; the app's .cargo/config.toml must hold the line with target-feature=+crt-static that \
             framebind create writes, and a C or C++ library of the app must be built with /MT"
        ));
    }
    if !imports.iter().any(|name| name == KERNEL) {
        return Err(format!("the program's list of DLLs lacks {KERNEL}"));
    }
    let mut warnings = Vec::new();
    for name in imports {
        if WINDOWS_SYSTEM_DLLS.contains(&name.as_str()) {
            continue;
        }
        let is_api_set = API_SETS.iter().any(|start| name.starts_with(start));
        if !is_api_set && !is_here(name) {
            return Err(format!(
                "the program needs {name}, which is not in this PC's System32, the one folder it is \
                 looked for in, so the program would not start; link the library into the program"
            ));
        }
        warnings.push(format!(
            "warning: the program needs {name}, which is not one of the DLLs this tool knows as a part of \
             Windows; on a PC without it the program does not start"
        ));
    }
    Ok(warnings)
}

/// Whether the program was linked as `framebind create` sets it up; the sentence of the first thing that
/// is wrong otherwise.
fn check_link(image: &PeImage, is_release: bool) -> Result<(), String> {
    // This flag alone: another one beside it adds a folder to the search.
    if image.dependent_load_flags != Some(LOAD_LIBRARY_SEARCH_SYSTEM32) {
        return Err(
            "a DLL beside the program could load in place of Windows' own; the desktop crate's \
             build.rs must pass the linker argument /DEPENDENTLOADFLAG:0x800, as framebind create \
             writes it"
                .to_owned(),
        );
    }
    if !image.has_version_resource || !image.has_manifest {
        return Err(format!(
            "the program has no version information or no manifest; the desktop crate's build.rs must \
             link the file {RESOURCES_VARIABLE} names, as framebind create writes it"
        ));
    }
    if is_release && image.subsystem != SUBSYSTEM_WINDOWS {
        return Err(
            "the release program opens a console window; the desktop crate's main.rs must start with \
             the windows_subsystem line framebind create writes"
                .to_owned(),
        );
    }
    if is_release && image.names_pdb_folder {
        return Err(
            "the release program holds the folder of its PDB file, a path of this machine; take the \
             linker argument /PDBALTPATH out of the build script or .cargo/config.toml, and Rust \
             writes the file's name alone"
                .to_owned(),
        );
    }
    Ok(())
}
