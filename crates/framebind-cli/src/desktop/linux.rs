//! `build linux`: the program, the app's assets, its desktop entry and its icon in
//! `target/desktop/linux/<debug|release>/`, and an archive of that folder for a release.
//!
//! The program may link only [`LINUX_LIBRARIES`] and may name no search path. The host opens every
//! other library at run time, and a search path would change where those come from.
//!
//! On NixOS a program names the loader and the search path of the Nix store. `run` allows that in a
//! debug build, and nothing else does.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::entry;
use super::route::{
    Built, CargoBuild, DesktopApp, OutFolder, Purpose, Request, find_app, program_name,
};
use super::ship::{Archive, Parts, Shipment, packs, run_tar, unread};
use super::signing::Gpg;
use crate::arguments::is_exec_path;
use crate::binary::BinaryFile;
use crate::binary::elf::{self, ElfLinks, ElfMachine};
use crate::cargo_report::Program;
use crate::exit::Failure;
use crate::pins::LINUX_LIBRARIES;
use crate::system::{Os, SharedMode, System};
use crate::tools::{self, rust_probe};

/// The refusal on another system.
const NEEDS_LINUX: &str =
    "Linux apps build on a Linux machine; the guide's desktop section says why";

/// Every Rust program needs it, so a list without it is incomplete.
const C_LIBRARY: &str = "libc.so.6";

/// Beside the desktop crate's `Cargo.toml`.
const ICON_FILE: &str = "icon.svg";

/// A processor a Linux app is built for.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) triple: &'static str,
    machine: ElfMachine,
    /// The processor in the archive's name.
    processor: &'static str,
    /// The dynamic loader of this processor.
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
    let gpg = Gpg::find(request, &app)?;
    let shown = format!("target/desktop/linux/{}", request.profile());
    let place = below(&app.folder, &shown);
    check_exec_path(request, &place)?;
    if request.options.allow_screenshots {
        request.say("Linux has no screen-capture block, so --allow-screenshots changes nothing")?;
    }
    let target = host_target(&app, request)?;
    app.ready(request, target.triple)?;
    let compiled = app.cargo_program(
        request,
        &CargoBuild {
            triple: target.triple,
            variable: None,
            linker_variables: &[],
            feature: None,
        },
    )?;
    let built = compiled.program;
    let name = program_name(&built.path)?;
    let archive = tar.map(|tar| {
        let name = format!("{name}-{}-linux-{}", built.version, target.processor);
        let file = format!("{name}.tar.gz");
        Archive {
            tar,
            name,
            signature: Some(format!("{file}.asc")),
            file,
        }
    });
    let parts = LinuxParts {
        request,
        app: &app,
        name,
        built: &built,
        has_notifications: compiled.has_notifications,
        target,
        gpg,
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
    has_notifications: bool,
    target: &'static Target,
    /// For `--sign`.
    gpg: Option<Gpg<'a>>,
    /// The program's final path, for the desktop entry.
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

    /// The options are those of GNU tar. `TAR_OPTIONS` is removed, the archive names no user, and its
    /// order does not depend on the disk's.
    fn pack(&self, tar: &Path, out: &OutFolder<'_>, name: &str, file: &str) -> Result<(), Failure> {
        let invocation = rust_probe(self.request.system, tar, &out.work)
            .remove("TAR_OPTIONS")
            .without_input()
            .args(["--create", "--gzip"])
            .arg(format!("--file={file}"))
            .args(["--sort=name", "--owner=0", "--group=0", "--numeric-owner"])
            .arg(format!("--transform=s,^release,{name},"))
            .arg("release");
        if run_tar(self.request, &invocation) {
            return Ok(());
        }
        Err(Failure::step_failed(
            "tar could not pack the release (GNU tar and gzip are needed); its error is above",
        ))
    }

    /// Linux checks no signature as a program starts, so the archive gets one.
    fn sign_archive(
        &self,
        out: &OutFolder<'_>,
        file: &str,
        signature: &str,
    ) -> Result<(), Failure> {
        match &self.gpg {
            Some(gpg) => gpg.sign(&out.work, file, signature),
            None => Ok(()),
        }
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

/// The linker of nixpkgs writes the Nix store's loader into every program.
fn is_nix_loader(loader: &str, target: &Target) -> bool {
    loader.starts_with("/nix/store/")
        && Path::new(loader).file_name() == Path::new(target.loader).file_name()
}

/// Joins with `/` on any machine, since the text goes into the desktop entry.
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

/// Refuses a folder that a debug build's desktop entry cannot name. A run needs no entry, and a
/// release names no path of this machine.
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

/// `path` as text, when a desktop entry can hold it.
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

/// Checks that the program links only what every Linux desktop has. The error is a sentence. Names
/// read from the program are printable ASCII ([`crate::binary`]).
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
    /// What the desktop entry starts: the path of `--exec`, else the name alone in a release, else
    /// the program where it was built.
    fn exec(&self) -> Option<&str> {
        if let Some(path) = &self.request.options.exec {
            return Some(path);
        }
        if self.request.is_release() {
            return Some(self.name);
        }
        exec_text(&self.program)
    }

    /// Writes the desktop entry and the icon to `share/`, named after the app id. GNOME shows no
    /// notification of an app without an entry.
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
        if self.has_notifications {
            self.write_service(out, exec)?;
        }
        request.say("ok share")
    }

    /// Writes the file by which the session bus starts the app for a tap on a notification.
    ///
    /// With this file installed, the plugin offers taps. One that names no program would lose them,
    /// so none is written then.
    fn write_service(&self, out: &OutFolder<'_>, exec: &str) -> Result<(), Failure> {
        let id = &self.app.settings.id;
        let Some(text) = entry::service_text(id, exec) else {
            return self.request.say(
                "The D-Bus service file for taps on notifications is not written: it needs the \
                 installed program's absolute path, with no quote, backslash, backtick or $; \
                 --exec <path> names it.",
            );
        };
        let services = shared_folder(out, &["share", "dbus-1", "services"])?;
        let file = below(&services, &format!("{id}.service"));
        let system = self.request.system;
        system
            .write_new(&file, text.as_bytes())
            .and_then(|()| system.set_mode(&file, SharedMode::Reads))
            .map_err(|_| out.unwritable())
    }
}

/// Makes the folder with every parent open to all users.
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
