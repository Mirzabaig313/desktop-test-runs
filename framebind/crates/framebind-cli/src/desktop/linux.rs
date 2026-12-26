//! `build linux`: the program, its desktop entry and icon in `target/desktop/linux/<debug|release>/`
//! of the app, and for a release an archive of that folder beside it.
//!
//! The program is checked where it ships, by the tool's own ELF reader: the processor, the dynamic
//! loader, and that it names only the libraries of [`LINUX_LIBRARIES`] and no place to look for
//! others. The host loads the rest itself (Wayland, the Vulkan loader, fontconfig), and a search path
//! in the program would change where those come from too.
//!
//! A program for NixOS names the Nix store's loader and search path: a debug `run` takes it, and no
//! build that ships does.
//!
//! The tool installs nothing. The archive is made by the system's GNU tar, with no name or number of
//! the user who built it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::entry;
use super::route::{
    Built, CargoBuild, DesktopApp, OutFolder, Purpose, Request, find_app, program_name,
};
use super::ship::{Archive, Parts, Shipment, packs, run_tar, unread};
use crate::arguments::is_exec_path;
use crate::binary::BinaryFile;
use crate::binary::elf::{self, ElfLinks, ElfMachine};
use crate::cargo_report::Program;
use crate::exit::Failure;
use crate::pins::LINUX_LIBRARIES;
use crate::system::{Os, SharedMode, System};
use crate::tools::{self, rust_probe};

/// The sentence of a Linux route on another system.
const NEEDS_LINUX: &str =
    "Linux apps build on a Linux machine; the guide's desktop section says why";

/// The library every Rust program of these targets needs, so a list without it was not read whole.
const C_LIBRARY: &str = "libc.so.6";

/// The icon's name beside the desktop crate's `Cargo.toml`.
const ICON_FILE: &str = "icon.svg";

/// One processor a Linux app is built for.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) triple: &'static str,
    machine: ElfMachine,
    /// The processor's name in the archive's.
    processor: &'static str,
    /// The dynamic loader the kernel starts such a program with.
    loader: &'static str,
}

pub(super) const TARGETS: [Target; 2] = [
    Target {
        triple: "x86_64-unknown-linux-gnu",
        machine: ElfMachine::X86_64,
        processor: "x86_64",
        loader: "/lib64/ld-linux-x86-64.so.2",
    },
    Target {
        triple: "aarch64-unknown-linux-gnu",
        machine: ElfMachine::Aarch64,
        processor: "aarch64",
        loader: "/lib/ld-linux-aarch64.so.1",
    },
];

/// Builds the app and prints where it is.
pub(super) fn build(request: &Request<'_>) -> Result<Built, Failure> {
    let system = request.system;
    if system.os() != Os::Linux {
        return Err(Failure::setup(NEEDS_LINUX));
    }
    let app = find_app(system, "linux", |platforms| platforms.linux)?;
    let tar = packs(request).then(|| find_tar(system)).transpose()?;
    let shown = format!("target/desktop/linux/{}", request.profile());
    let place = below(&app.folder, &shown);
    check_exec_path(request, &place)?;
    if request.options.allow_screenshots {
        request.say("Linux has no screen-capture block, so --allow-screenshots changes nothing")?;
    }
    let target = host_target(&app, request)?;
    app.ready(request, target.triple)?;
    let built = app.cargo_program(
        request,
        &CargoBuild {
            triple: target.triple,
            variable: None,
            linker_variables: &[],
            feature: None,
        },
    )?;
    let name = program_name(&built.path)?;
    let archive = tar.map(|tar| {
        let name = format!("{name}-{}-linux-{}", built.version, target.processor);
        let file = format!("{name}.tar.gz");
        Archive { tar, name, file }
    });
    let parts = LinuxParts {
        request,
        app: &app,
        name,
        built: &built,
        target,
        program: below(&place, name),
    };
    let shipment = Shipment {
        request,
        app: &app,
        built: &built,
        name,
        place,
        shown,
        archive,
    };
    let program = shipment.ship(&parts)?;
    Ok(Built {
        program,
        folder: app.folder,
    })
}

struct LinuxParts<'a> {
    request: &'a Request<'a>,
    app: &'a DesktopApp,
    /// The program's file name.
    name: &'a str,
    built: &'a Program,
    target: &'static Target,
    /// Where the program ends, for the desktop entry.
    program: PathBuf,
}

impl Parts for LinuxParts<'_> {
    fn check(&self, program: &Path) -> Result<Option<String>, Failure> {
        let links = self.check_program(program)?;
        Ok(links.glibc.map(|(major, minor)| {
            format!(
                "glibc: {major}.{minor} or newer; the program does not start on a system with an \
                 older one"
            )
        }))
    }

    fn fill(&self, out: &OutFolder<'_>) -> Result<(), Failure> {
        self.write_share(out)
    }

    /// The options are GNU tar's, which every distribution with glibc has. `TAR_OPTIONS` of the
    /// developer's shell does not reach it, and `gzip`, which tar starts, comes from the absolute
    /// `PATH` entries.
    fn pack(&self, tar: &Path, out: &OutFolder<'_>, name: &str, file: &str) -> Result<(), Failure> {
        let invocation = rust_probe(self.request.system, tar, &out.work)
            .remove("TAR_OPTIONS")
            .without_input()
            .args(["--create", "--gzip"])
            .arg(format!("--file={file}"))
            .args(["--owner=0", "--group=0", "--numeric-owner"])
            .arg(format!("--transform=s,^release,{name},"))
            .arg("release");
        if run_tar(self.request, &invocation) {
            return Ok(());
        }
        Err(Failure::step_failed(
            "tar could not pack the release (GNU tar and gzip are needed); its error is above",
        ))
    }

    fn advice(&self) -> Option<String> {
        let names_the_program_alone =
            self.request.is_release() && self.request.options.exec.is_none();
        names_the_program_alone.then(|| {
            format!(
                "The desktop entry in share/ starts the program by its name, so a desktop ignores \
                 the entry until {} is in a folder on PATH; --exec <path> names the place it will be \
                 installed at.",
                self.name
            )
        })
    }
}

impl LinuxParts<'_> {
    fn check_program(&self, program: &Path) -> Result<ElfLinks, Failure> {
        let request = self.request;
        let links = BinaryFile::open(request.system, program)
            .and_then(|file| elf::read(&file, self.target.machine))
            .map_err(unread)?;
        let is_nix = links
            .interpreter
            .as_deref()
            .is_some_and(|loader| is_nix_loader(loader, self.target));
        if is_nix {
            if request.is_release() || request.purpose == Purpose::Ship {
                return Err(Failure::step_failed(
                    "the program starts with the dynamic loader of this machine's Nix store, so it \
                     runs on NixOS only; framebind run linux starts it here, and a program for other \
                     systems is built on one of them",
                ));
            }
            request.warn("note: this program runs on NixOS only: it loads from the Nix store");
        }
        check_links(&links, self.target, is_nix).map_err(Failure::step_failed)?;
        Ok(links)
    }
}

/// Whether `loader` is `target`'s dynamic loader in the Nix store, which nixpkgs' linker writes into
/// every program, with a RUNPATH of the store's folders.
fn is_nix_loader(loader: &str, target: &Target) -> bool {
    loader.starts_with("/nix/store/")
        && Path::new(loader).file_name() == Path::new(target.loader).file_name()
}

/// `relative`, whose parts are joined by `/`, below `folder`, in Linux's form on whatever machine
/// the tests run: the text goes into the desktop entry.
fn below(folder: &Path, relative: &str) -> PathBuf {
    let mut path = OsString::from(folder);
    path.push("/");
    path.push(relative);
    path.into()
}

fn find_tar(system: &dyn System) -> Result<PathBuf, Failure> {
    tools::tar(system)
        .ok_or_else(|| Failure::setup("tar is not on PATH, and a release build packs with it"))
}

/// A debug build's desktop entry holds the program's path in `place`, so a folder an entry cannot name
/// is refused, unless `--exec` names another place. A run needs no entry and goes on without one, and
/// a release's holds no path of this machine.
fn check_exec_path(request: &Request<'_>, place: &Path) -> Result<(), Failure> {
    let writes_path =
        !request.is_release() && request.purpose == Purpose::Ship && request.options.exec.is_none();
    if !writes_path || exec_text(&below(place, "program")).is_some() {
        return Ok(());
    }
    Err(Failure::setup(
        "a desktop entry cannot name a program in this folder: its path holds a = or a %, or a \
         character that is not plain ASCII; move the app, or name the installed program with --exec \
         <path>",
    ))
}

/// `path` as the program of a desktop entry, when it can be one.
fn exec_text(path: &Path) -> Option<&str> {
    path.to_str().filter(|text| is_exec_path(text))
}

fn host_target(app: &DesktopApp, request: &Request<'_>) -> Result<&'static Target, Failure> {
    let triple = app.host_triple(request)?;
    TARGETS
        .iter()
        .find(|target| target.triple == triple)
        .ok_or_else(|| {
            Failure::setup(
                "the app's Rust toolchain is not one for glibc on x86_64 or aarch64, the two a Linux \
                 app is built for; framebind doctor names what it found",
            )
        })
}

/// Whether the program asks the dynamic loader for what a Framebind app needs and no more; the
/// sentence of the first thing that is wrong otherwise. A name read from the program is printable
/// ASCII (`binary`), so it is printed. With `is_nix` the loader is the Nix store's, and a search path
/// goes with it.
fn check_links(links: &ElfLinks, target: &Target, is_nix: bool) -> Result<(), String> {
    if !is_nix && links.interpreter.as_deref() != Some(target.loader) {
        return Err(format!(
            "the program does not start with the system's dynamic loader, {}",
            target.loader
        ));
    }
    for (is_there, entry) in [
        (links.has_rpath && !is_nix, "an RPATH entry"),
        (links.has_runpath && !is_nix, "a RUNPATH entry"),
        (links.has_audit, "an audit library"),
        (links.has_filter, "a filter library"),
    ] {
        if is_there {
            return Err(format!(
                "the program names {entry}, which changes where its libraries load from; a linker \
                 argument of a build script or of .cargo/config.toml adds it"
            ));
        }
    }
    let is_listed = |name: &&String| LINUX_LIBRARIES.contains(&name.as_str());
    if let Some(other) = links.needed.iter().find(|name| !is_listed(name)) {
        return Err(format!(
            "the program needs {other}, which is not a library every Linux desktop has; link it \
             into the program, or load it as the app runs"
        ));
    }
    if !links.needed.iter().any(|name| name == C_LIBRARY) {
        return Err(format!("the program's list of libraries lacks {C_LIBRARY}"));
    }
    Ok(())
}

impl LinuxParts<'_> {
    /// What the desktop entry starts: the path `--exec` names; else, in a release, the program's name
    /// alone, which says nothing about this machine; else the program where it ends, when an entry can
    /// name that place.
    fn exec(&self) -> Option<&str> {
        if let Some(path) = &self.request.options.exec {
            return Some(path);
        }
        if self.request.is_release() {
            return Some(self.name);
        }
        exec_text(&self.program)
    }

    /// `share/` beside the program: the desktop entry, without which GNOME shows none of the app's
    /// notifications, and the icon, both named after the app id, for a package to install.
    fn write_share(&self, out: &OutFolder<'_>) -> Result<(), Failure> {
        let request = self.request;
        let Some(exec) = self.exec() else {
            return request.say("share/ is not written: a desktop entry cannot name this folder");
        };
        let system = request.system;
        let settings = &self.app.settings;
        let id = &settings.id;
        let entries = shared_folder(out, &["share", "applications"])?;
        let icons = shared_folder(out, &["share", "icons", "hicolor", "scalable", "apps"])?;
        let entry_file = below(&entries, &format!("{id}.desktop"));
        system
            .write_new(&entry_file, entry::text(settings, exec).as_bytes())
            .and_then(|()| system.set_mode(&entry_file, SharedMode::Reads))
            .map_err(|_| out.unwritable())?;
        let icon = self.built.manifest.with_file_name(ICON_FILE);
        if !system.is_file(&icon) {
            return Err(Failure::setup(
                "the desktop crate has no icon.svg beside its Cargo.toml; framebind create writes \
                 one for an app with linux",
            ));
        }
        let icon_file = below(&icons, &format!("{id}.svg"));
        system
            .copy_file(&icon, &icon_file)
            .and_then(|()| system.set_mode(&icon_file, SharedMode::Reads))
            .map_err(|_| {
                Failure::step_failed(format!(
                    "the desktop crate's icon.svg cannot be copied into {} (a link is not followed)",
                    out.shown
                ))
            })?;
        request.say("ok share")
    }
}

/// The folder `parts` name below the one that ships, each of them one every user may open.
fn shared_folder(out: &OutFolder<'_>, parts: &[&str]) -> Result<PathBuf, Failure> {
    let mut folder = out.path.clone();
    for part in parts {
        folder = below(&folder, part);
        out.system
            .create_dir_all(&folder)
            .and_then(|()| out.system.set_mode(&folder, SharedMode::Runs))
            .map_err(|_| out.unwritable())?;
    }
    Ok(folder)
}
