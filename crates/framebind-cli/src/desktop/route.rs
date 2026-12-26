//! What the build of every desktop system shares: the app and its settings, cargo's build of the
//! program, and the copy of it in the folder that ships.

use std::cell::Cell;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::arguments::{BuildOptions, Profile};
use crate::cargo_report::{Package, Program, package_in, program_in};
use crate::exit::{Failure, Outcome};
use crate::output::Console;
use crate::project::desktop::{DESKTOP_FILE, DesktopSettings, read_desktop};
use crate::project::platforms::Platforms;
use crate::project::workspace::{Workspace, lock_and_fetch};
use crate::project::{self, version};
use crate::system::{ErrorTo, Os, SharedMode, System, announce};
use crate::tools::{self, rust_probe};

/// The variables `framebind_desktop::app!` reads the window's title and the app id from as it
/// compiles.
const TITLE_VARIABLE: &str = "FRAMEBIND_DESKTOP_TITLE";
const APP_ID_VARIABLE: &str = "FRAMEBIND_DESKTOP_APP_ID";

/// The longest name of a program: it goes into the name of the archive.
const MAX_PROGRAM_NAME_BYTES: usize = 64;

/// What a build is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    /// `build`: everything a developer hands on.
    Ship,
    /// `run`: the program to start here, with no archive.
    Run,
}

/// One build as it was asked for.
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

    /// The build type's name, which is the name of the folder that ships.
    pub(super) fn profile(&self) -> &'static str {
        if self.is_release() {
            "release"
        } else {
            "debug"
        }
    }

    /// Prints `text` and a line feed on standard output. A reader that stops reading (`| head -n 1`)
    /// does not stop the build: it ends with exit 0, so it must be done.
    pub(super) fn say(&self, text: &str) -> Result<(), Failure> {
        match self.console.out(&format!("{text}\n")) {
            Err(closed) if closed.outcome() == Outcome::Done => Ok(()),
            printed => printed,
        }
    }

    /// Prints `text` and a line feed on standard error.
    pub(super) fn warn(&self, text: &str) {
        self.console.err(&format!("{text}\n"));
    }
}

/// A program that was built and passed its checks.
pub(super) struct Built {
    /// The program in the folder that ships.
    pub(super) program: PathBuf,
    /// The app's root folder.
    pub(super) folder: PathBuf,
}

/// What one system adds to cargo's build.
pub(super) struct CargoBuild<'a> {
    pub(super) triple: &'a str,
    /// A variable the desktop crate's build script reads.
    pub(super) variable: Option<(&'static str, &'a Path)>,
    /// Variables of the linker that would change what `.cargo/config.toml` says, beside `RUSTFLAGS`.
    pub(super) linker_variables: &'static [&'static str],
    /// A feature of the host to turn on.
    pub(super) feature: Option<&'static str>,
}

/// The app a desktop build is of, and the cargo that builds it.
pub(super) struct DesktopApp {
    /// The app's root folder, its Cargo workspace.
    pub(super) folder: PathBuf,
    pub(super) settings: DesktopSettings,
    cargo: PathBuf,
}

/// The app from the current folder up, whose settings must list the platform `word`, which `lists`
/// reads from them.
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
    if !system.is_file(&folder.join("Cargo.toml")) {
        return Err(Failure::setup(format!(
            "the folder of {DESKTOP_FILE} has no Cargo.toml, and it must be the app's workspace"
        )));
    }
    let cargo = tools::cargo(system).ok_or_else(|| {
        Failure::setup(
            "cargo is not on PATH or in ~/.cargo/bin; framebind doctor shows how to install it",
        )
    })?;
    Ok(DesktopApp {
        folder,
        settings,
        cargo,
    })
}

impl DesktopApp {
    /// The triple the app's Rust toolchain is itself built for: a desktop app is built on the system
    /// and the processor it is for.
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

    /// The app's workspace as a cargo step sees it.
    pub(super) fn workspace(&self) -> Workspace<'_> {
        Workspace {
            cargo: &self.cargo,
            folder: &self.folder,
            place: "the app's folder",
        }
    }

    /// The desktop crate as cargo knows it before a build.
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

    /// The lock, the crates `triple` needs and the version check.
    pub(super) fn ready(&self, request: &Request<'_>, triple: &str) -> Result<(), Failure> {
        let workspace = self.workspace();
        lock_and_fetch(request.system, request.verbose, &workspace, Some(triple))?;
        version::check_desktop(request.system, request.verbose, &workspace)
    }

    /// `cargo build` of the desktop crate, as `build` has it: the one program it reports. The title and the
    /// app id reach the program as it is compiled. Compiler flags left in the developer's shell do not
    /// reach it, as in the other builds: one could turn on code that is for tests only, or take the
    /// place of the flags in `.cargo/config.toml`. A line names the variables that are set.
    pub(super) fn cargo_program(
        &self,
        request: &Request<'_>,
        build: &CargoBuild<'_>,
    ) -> Result<Program, Failure> {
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
        let status = request
            .system
            .run_lines(&invocation, ErrorTo::Terminal, &mut |line| {
                programs.extend(program_in(line));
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
                Ok(program)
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

/// The file name of `program`, which goes into other names: letters, digits, `_`, `-` and `.`,
/// starting with a letter or a digit.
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

/// The most times a finished folder is put in place while other builds do the same.
const MAX_PLACE_TRIES: u32 = 100;

/// The most times a rename that Windows refuses is tried again, with the pause before each.
pub(super) const MAX_BUSY_TRIES: u32 = 20;
const BUSY_PAUSE_MS: u64 = 100;

/// Windows' numbers for a file another program holds open (`ERROR_SHARING_VIOLATION`,
/// `ERROR_LOCK_VIOLATION`). The standard library has no kind for them.
const HELD_OPEN: [i32; 2] = [32, 33];

/// Renames `from` to `to`. Windows refuses to rename a file or folder that another program holds open,
/// and a virus scanner opens what was just written: such a refusal is tried again for a short time. A
/// folder that is already at `to` is no such refusal, whatever Windows calls it.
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

/// The folder that ships, while it is made. It is filled in a folder of this run's own, beside the
/// place where it ends, and renamed once it is complete: two builds at once do not see each other's
/// work, and the last one's result stays. A build that fails changes nothing in that place; when the
/// folder that was there cannot be put back, it is kept in this run's own. What a killed run leaves is
/// its own hidden folder, which no other run touches.
pub(super) struct OutFolder<'a> {
    pub(super) system: &'a dyn System,
    /// This run's own folder. Nothing else writes in it.
    pub(super) work: PathBuf,
    /// The folder that ships, in `work`.
    pub(super) path: PathBuf,
    /// Where it ends.
    target: PathBuf,
    /// The place as a message names it, relative to the app.
    pub(super) shown: String,
    /// Whether this run's folder holds the one that shipped before and could not be put back.
    keeps_old: Cell<bool>,
}

impl<'a> OutFolder<'a> {
    /// An empty folder that will end at `target`.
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
            // The refusal below is the one to report.
            let _ = out.discard_work();
            return Err(out.unwritable());
        }
        Ok(out)
    }

    /// Puts the finished folder in its place. A folder with files cannot be renamed over, so the one
    /// that is there moves into this run's folder first; when another build puts its own there in
    /// between, that one moves too. A last step that fails puts the moved folder back.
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

    /// Puts the folder `moved` of this run's own back in the place, and returns the refusal. When
    /// that fails too the folder is kept where it is, and the refusal says where; a folder another
    /// build put in the place meanwhile takes its part.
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

    /// This run's own folder as a message names it, relative to the app.
    pub(super) fn shown_work(&self) -> String {
        let name = self.work.file_name().unwrap_or_default().to_string_lossy();
        match self.shown.rsplit_once('/') {
            Some((parent, _)) => format!("{parent}/{name}"),
            None => name.into_owned(),
        }
    }

    /// Takes this run's own folder away, with what is left in it, unless it keeps the last good one.
    /// False when it is still there and nothing said so.
    pub(super) fn discard_work(&self) -> bool {
        self.keeps_old.get() || self.system.remove_dir_all(&self.work).is_ok()
    }

    /// The refusal of a write in the folder.
    pub(super) fn unwritable(&self) -> Failure {
        unwritable(self.system, &self.shown)
    }

    /// Copies `program` into the folder as `to`, for every user to run.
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
