//! What the Linux and the Windows build share: the app and its settings, cargo's build and the
//! folder that ships.

use std::cell::Cell;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::arguments::{BuildOptions, Profile};
use crate::assets::Assets;
use crate::cargo_report::{self, Package, Program, package_in, program_in};
use crate::exit::{Failure, Outcome};
use crate::output::Console;
use crate::project::desktop::{DESKTOP_FILE, DesktopSettings, read_desktop};
use crate::project::platforms::Platforms;
use crate::project::workspace::{Workspace, has_manifest, lock_and_fetch};
use crate::project::{self, version};
use crate::system::{ErrorTo, Os, SharedMode, System, announce};
use crate::tools::{self, rust_probe};

/// `framebind_desktop::app!` reads these two at compile time.
const TITLE_VARIABLE: &str = "FRAMEBIND_DESKTOP_TITLE";
const APP_ID_VARIABLE: &str = "FRAMEBIND_DESKTOP_APP_ID";

/// The library of `framebind-plugin-notifications-desktop`.
const NOTIFICATIONS_LIBRARY: &str = "framebind_plugin_notifications_desktop";

/// The name becomes part of the archive's name.
const MAX_PROGRAM_NAME_BYTES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    /// For `build`: everything a developer hands on.
    Ship,
    /// For `run`: no archive.
    Run,
}

pub(super) struct Request<'a> {
    pub(super) options: &'a BuildOptions,
    pub(super) purpose: Purpose,
    pub(super) verbose: bool,
    pub(super) system: &'a dyn System,
    pub(super) console: &'a dyn Console,
}

impl Request<'_> {
    pub(super) fn is_release(&self) -> bool {
        self.options.profile == Profile::Release
    }

    /// Also the name of the folder that ships.
    pub(super) fn profile(&self) -> &'static str {
        if self.is_release() {
            "release"
        } else {
            "debug"
        }
    }

    /// Prints a line. A reader that closed the pipe (`| head -n 1`) does not stop the build.
    pub(super) fn say(&self, text: &str) -> Result<(), Failure> {
        match self.console.out(&format!("{text}\n")) {
            Err(closed) if closed.outcome() == Outcome::Done => Ok(()),
            printed => printed,
        }
    }

    pub(super) fn warn(&self, text: &str) {
        self.console.err(&format!("{text}\n"));
    }
}

/// A program that passed its checks.
pub(super) struct Built {
    /// In the folder that ships.
    pub(super) program: PathBuf,
    /// The app's root folder.
    pub(super) folder: PathBuf,
}

/// What cargo made of the desktop crate.
pub(super) struct Compiled {
    pub(super) program: Program,
    /// The desktop crate depends on the notifications plugin's desktop half, itself or through
    /// another crate.
    pub(super) has_notifications: bool,
}

/// What one system adds to the `cargo build` call.
pub(super) struct CargoBuild<'a> {
    pub(super) triple: &'a str,
    /// A variable for the desktop crate's build script.
    pub(super) variable: Option<(&'static str, &'a Path)>,
    /// The linker's own variables, removed like `RUSTFLAGS`.
    pub(super) linker_variables: &'static [&'static str],
    /// A Cargo feature to turn on.
    pub(super) feature: Option<&'static str>,
}

/// The app, and the cargo that builds it.
pub(super) struct DesktopApp {
    /// The app's root folder. Its Cargo workspace is this folder or one above.
    pub(super) folder: PathBuf,
    pub(super) settings: DesktopSettings,
    pub(super) assets: Option<Assets>,
    cargo: PathBuf,
}

/// Finds the app from the current folder up. `lists` says whether the settings include the platform
/// `word`.
pub(super) fn find_app(
    system: &dyn System,
    word: &str,
    lists: fn(Platforms) -> bool,
) -> Result<DesktopApp, Failure> {
    let Some(folder) = project::locate(system)? else {
        return Err(Failure::setup(format!(
            "no {DESKTOP_FILE} in this folder or above; run framebind create <folder> to start an \
             app"
        )));
    };
    let Some(settings) = read_desktop(system, &folder)? else {
        return Err(Failure::setup(format!(
            "{DESKTOP_FILE} is not in this app's folder, and this build needs it; framebind create \
             writes it for an app with linux or windows"
        )));
    };
    if !lists(settings.platforms) {
        return Err(Failure::setup(format!(
            "desktop.platforms in {DESKTOP_FILE} has no {word}; add it to build for it"
        )));
    }
    if !has_manifest(system, &folder) {
        return Err(Failure::setup(format!(
            "no Cargo.toml in the folder of {DESKTOP_FILE} or above; the app must be in a Cargo \
             workspace"
        )));
    }
    let cargo = tools::cargo(system).ok_or_else(|| {
        Failure::setup(
            "cargo is not on PATH or in ~/.cargo/bin; framebind doctor shows how to install it",
        )
    })?;
    Ok(DesktopApp {
        assets: Assets::find(system, &folder)?,
        folder,
        settings,
        cargo,
    })
}

impl DesktopApp {
    /// The triple of the app's Rust toolchain. A desktop app is built on the system and the
    /// processor it is for.
    pub(super) fn host_triple(&self, request: &Request<'_>) -> Result<String, Failure> {
        let system = request.system;
        let rustc = tools::rustc(system, Some(&self.cargo)).ok_or_else(|| {
            Failure::setup("rustc is not found; framebind doctor shows how to install Rust")
        })?;
        let invocation = rust_probe(system, &rustc, &self.folder).arg("-vV");
        announce(&invocation, request.verbose);
        system
            .run(&invocation)
            .ok()
            .and_then(|captured| tools::host_triple(&captured))
            .ok_or_else(|| {
                Failure::setup(
                    "rustc -vV names no host; framebind doctor checks the app's Rust toolchain",
                )
            })
    }

    pub(super) fn workspace(&self) -> Workspace<'_> {
        Workspace {
            cargo: &self.cargo,
            folder: &self.folder,
            place: "the app's folder",
        }
    }

    /// What cargo knows about the desktop crate before the build.
    pub(super) fn package(&self, request: &Request<'_>) -> Result<Package, Failure> {
        let invocation = rust_probe(request.system, &self.cargo, &self.folder).args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--locked",
            "--offline",
        ]);
        announce(&invocation, request.verbose);
        let captured = request
            .system
            .capture_output(&invocation)
            .map_err(|_| Failure::step_failed("cargo cannot be run"))?;
        if !captured.status.succeeded() {
            return Err(Failure::step_failed(
                "cargo metadata failed in the app's folder; its error is above",
            ));
        }
        package_in(
            &String::from_utf8_lossy(&captured.output),
            &self.settings.crate_name,
        )
        .ok_or_else(|| {
            Failure::step_failed(
                "cargo metadata names no crate of the app that desktop.crate names, or one in a folder \
                 whose path holds a quote",
            )
        })
    }

    /// Makes the lock, fetches the crates and checks the app's Framebind version.
    pub(super) fn ready(&self, request: &Request<'_>, triple: &str) -> Result<(), Failure> {
        let workspace = self.workspace();
        lock_and_fetch(request.system, request.verbose, &workspace, Some(triple))?;
        version::check_desktop(request.system, request.verbose, &workspace)
    }

    /// Builds the desktop crate, which has one program.
    ///
    /// Compiler flags from the environment are removed, with a note. They would replace the flags
    /// in `.cargo/config.toml`, or turn on code that is only for tests.
    pub(super) fn cargo_program(
        &self,
        request: &Request<'_>,
        build: &CargoBuild<'_>,
    ) -> Result<Compiled, Failure> {
        let triple = build.triple;
        let of_target = format!(
            "CARGO_TARGET_{}_RUSTFLAGS",
            triple.to_uppercase().replace('-', "_")
        );
        let mut flags = vec![
            "RUSTFLAGS",
            "CARGO_ENCODED_RUSTFLAGS",
            "CARGO_BUILD_RUSTFLAGS",
            of_target.as_str(),
        ];
        flags.extend(build.linker_variables);
        let is_set = |name: &&str| {
            let value = request.system.var(name);
            value.is_some_and(|value| !value.is_empty())
        };
        let set: Vec<&str> = flags.iter().copied().filter(is_set).collect();
        if !set.is_empty() {
            request.warn(&format!(
                "note: this build does not use {} of the environment; flags for the app go into \
                 .cargo/config.toml",
                set.join(", ")
            ));
        }
        let mut invocation = rust_probe(request.system, &self.cargo, &self.folder)
            .set(TITLE_VARIABLE, &self.settings.title)
            .set(APP_ID_VARIABLE, &self.settings.id);
        if let Some((name, path)) = build.variable {
            invocation = invocation.set(name, path);
        }
        invocation = invocation
            .args(["build", "--locked", "-p", &self.settings.crate_name])
            .args(["--target", triple]);
        if request.is_release() {
            invocation = invocation.arg("--release");
        }
        if let Some(feature) = build.feature {
            invocation = invocation.args(["--features", feature]);
        }
        invocation = invocation.arg("--message-format=json-render-diagnostics");
        for name in flags {
            invocation = invocation.remove(name);
        }
        announce(&invocation, request.verbose);
        let mut programs = Vec::new();
        let mut has_notifications = false;
        let status = request
            .system
            .run_lines(&invocation, ErrorTo::Terminal, &mut |line| {
                programs.extend(program_in(line));
                has_notifications |= cargo_report::is_library(line, NOTIFICATIONS_LIBRARY);
            })
            .map_err(|_| Failure::step_failed("cargo cannot be run"))?
            .status;
        if !status.succeeded() {
            return Err(Failure::step_failed(
                "cargo build of the desktop crate failed; its error is above",
            ));
        }
        let mut programs = programs.into_iter();
        match (programs.next(), programs.next()) {
            (Some(program), None) => {
                request.say("ok cargo")?;
                Ok(Compiled {
                    program,
                    has_notifications,
                })
            }
            (Some(_), Some(_)) => Err(Failure::step_failed(
                "the desktop crate has more than one program; an app ships one",
            )),
            _ => Err(Failure::step_failed(
                "cargo reported no program of the desktop crate; desktop.crate must name a package \
                 with one, and the target folder's path may hold no quote, nor a backslash on Linux",
            )),
        }
    }
}

/// The program's file name. It goes into other names, so only letters, digits, `_`, `-` and `.` are
/// allowed.
pub(super) fn program_name(program: &Path) -> Result<&str, Failure> {
    let is_tidy = |name: &&str| {
        name.len() <= MAX_PROGRAM_NAME_BYTES
            && name.starts_with(|first: char| first.is_ascii_alphanumeric())
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    };
    program
        .file_name()
        .and_then(|name| name.to_str())
        .filter(is_tidy)
        .ok_or_else(|| {
            Failure::setup(
                "the program's name is not one of letters, digits, _, - and . (at most 64, starting \
                 with a letter or digit); change it in the desktop crate's Cargo.toml",
            )
        })
}

/// How often to try again when another build puts its folder in the same place.
const MAX_PLACE_TRIES: u32 = 100;

/// How often to repeat a rename that Windows refuses.
pub(super) const MAX_BUSY_TRIES: u32 = 20;
const BUSY_PAUSE_MS: u64 = 100;

/// `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`, for which `ErrorKind` has no name.
const HELD_OPEN: [i32; 2] = [32, 33];

/// Renames a file or a folder.
///
/// Windows refuses that while another program holds it open, as a virus scanner does with new
/// files, so it is tried again for a while. Windows also answers `PermissionDenied` when a folder
/// is at `to`, which is reported as `AlreadyExists`.
pub(super) fn rename_when_free(system: &dyn System, from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        let Err(error) = system.rename(from, to) else {
            return Ok(());
        };
        let is_held = error
            .raw_os_error()
            .is_some_and(|number| HELD_OPEN.contains(&number));
        let is_refused =
            system.os() == Os::Windows && (is_held || error.kind() == ErrorKind::PermissionDenied);
        if is_refused && system.exists(to) && !system.is_file(to) {
            return Err(ErrorKind::AlreadyExists.into());
        }
        if !is_refused || tries == MAX_BUSY_TRIES {
            return Err(error);
        }
        tries += 1;
        system.pause(Duration::from_millis(BUSY_PAUSE_MS));
    }
}

/// The folder that ships, while it is being made.
///
/// It is filled inside a work folder of this run and renamed when it is complete. Two builds at
/// once do not see each other's files, and a build that fails leaves the old folder in place.
pub(super) struct OutFolder<'a> {
    pub(super) system: &'a dyn System,
    /// The work folder. No other run writes in it.
    pub(super) work: PathBuf,
    /// The new folder, inside `work`.
    pub(super) path: PathBuf,
    /// Its final place.
    target: PathBuf,
    /// The final place as messages name it, relative to the app.
    pub(super) shown: String,
    /// The work folder holds the old folder, which could not be put back.
    keeps_old: Cell<bool>,
}

impl<'a> OutFolder<'a> {
    /// Makes an empty folder that will end at `target`.
    pub(super) fn make(
        system: &'a dyn System,
        target: PathBuf,
        shown: String,
    ) -> Result<Self, Failure> {
        let (Some(parent), Some(name)) = (target.parent(), target.file_name()) else {
            unreachable!("the folder is one of target/desktop");
        };
        let made = system
            .create_dir_all(parent)
            .and_then(|()| system.make_work_folder(&target));
        let work = made.map_err(|_| unwritable(system, &shown))?;
        let path = work.join(name);
        let out = Self {
            system,
            work,
            path,
            target,
            shown,
            keeps_old: Cell::new(false),
        };
        let made = system
            .create_dir_all(&out.path)
            .and_then(|()| system.set_mode(&out.path, SharedMode::Runs));
        if made.is_err() {
            // `unwritable` below is the error to report.
            let _ = out.discard_work();
            return Err(out.unwritable());
        }
        Ok(out)
    }

    /// Moves the finished folder to its place.
    ///
    /// A folder with files in it cannot be replaced by a rename, so the old one moves to the work
    /// folder first. Another build can put its own there in between, and then that one moves too.
    pub(super) fn place(&self) -> Result<(), Failure> {
        let mut moved = None;
        for attempt in 0..MAX_PLACE_TRIES {
            let name = format!("old-{attempt}");
            match rename_when_free(self.system, &self.target, &self.work.join(&name)) {
                Ok(()) => moved = Some(name),
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(_) => return Err(self.unwritable()),
            }
            match rename_when_free(self.system, &self.path, &self.target) {
                Ok(()) => return Ok(()),
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::AlreadyExists | ErrorKind::DirectoryNotEmpty
                    ) => {}
                Err(_) => return Err(self.put_back(moved.as_deref())),
            }
        }
        Err(self.unwritable())
    }

    /// Puts the old folder back after a failure and returns the error. When that fails too, the
    /// error says where the folder is.
    fn put_back(&self, moved: Option<&str>) -> Failure {
        let Some(name) = moved else {
            return self.unwritable();
        };
        match rename_when_free(self.system, &self.work.join(name), &self.target) {
            Ok(()) => self.unwritable(),
            Err(_) if self.system.exists(&self.target) => self.unwritable(),
            Err(_) => {
                self.keeps_old.set(true);
                Failure::step_failed(format!(
                    "{} cannot be written, and the folder of the build before could not be put back: \
                     it is whole in {}/{name}",
                    self.shown,
                    self.shown_work()
                ))
            }
        }
    }

    /// The work folder as messages name it, relative to the app.
    pub(super) fn shown_work(&self) -> String {
        let name = self.work.file_name().unwrap_or_default().to_string_lossy();
        match self.shown.rsplit_once('/') {
            Some((parent, _)) => format!("{parent}/{name}"),
            None => name.into_owned(),
        }
    }

    /// Removes the work folder, unless it holds the old folder. Returns false when that fails.
    pub(super) fn discard_work(&self) -> bool {
        self.keeps_old.get() || self.system.remove_dir_all(&self.work).is_ok()
    }

    /// The refusal of a write in this folder.
    pub(super) fn unwritable(&self) -> Failure {
        unwritable(self.system, &self.shown)
    }

    /// Copies `program` to `to` and lets every user run it.
    pub(super) fn take_program(&self, program: &Path, to: &Path) -> Result<(), Failure> {
        self.system
            .copy_file(program, to)
            .and_then(|()| self.system.set_mode(to, SharedMode::Runs))
            .map_err(|_| {
                Failure::step_failed(format!(
                    "the program cargo built cannot be copied into {}",
                    self.shown
                ))
            })
    }
}

fn unwritable(system: &dyn System, shown: &str) -> Failure {
    Failure::step_failed(if system.os() == Os::Windows {
        format!(
            "{shown} cannot be written: close the app if it still runs, and check that you may write \
             in the folder"
        )
    } else {
        format!("{shown} cannot be written; check that you may write in it")
    })
}
