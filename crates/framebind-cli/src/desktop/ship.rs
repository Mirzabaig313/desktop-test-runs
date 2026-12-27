//! What every desktop build does with the program cargo made: fills the folder that ships, checks the
//! program in it, packs a release, puts both in place and says what was made. What one system does in
//! its own way is its [`Parts`].

use std::path::{Path, PathBuf};

use super::route::{DesktopApp, OutFolder, Purpose, Request, rename_when_free};
use crate::binary::BinaryFile;
use crate::cargo_report::Program;
use crate::exit::Failure;
use crate::machine_paths;
use crate::system::{Invocation, announce};

/// One system's own part of a build.
pub(super) trait Parts {
    /// Checks the program at `program`, in the folder that ships. The line it answers, if any, tells
    /// where a release runs.
    fn check(&self, program: &Path) -> Result<Option<String>, Failure>;

    /// Puts what ships beside the program into the folder.
    fn fill(&self, _out: &OutFolder<'_>) -> Result<(), Failure> {
        Ok(())
    }

    /// Makes the archive's file `file` in the run's own folder, holding the folder that ships under the
    /// name `name`.
    fn pack(&self, tar: &Path, out: &OutFolder<'_>, name: &str, file: &str) -> Result<(), Failure>;

    /// What a developer has to know to use what was made, after its path.
    fn advice(&self) -> Option<String> {
        None
    }
}

/// The archive of a release: the tar that makes it, and its name without and with its ending.
pub(super) struct Archive {
    pub(super) tar: PathBuf,
    pub(super) name: String,
    pub(super) file: String,
}

/// One build once cargo made the program.
pub(super) struct Shipment<'a> {
    pub(super) request: &'a Request<'a>,
    pub(super) app: &'a DesktopApp,
    pub(super) built: &'a Program,
    /// The program's file name.
    pub(super) name: &'a str,
    /// The folder that ships.
    pub(super) place: PathBuf,
    /// That folder as a message names it, relative to the app.
    pub(super) shown: String,
    pub(super) archive: Option<Archive>,
}

impl Shipment<'_> {
    /// Does all of it and returns where the program is.
    pub(super) fn ship(self, parts: &dyn Parts) -> Result<PathBuf, Failure> {
        let system = self.request.system;
        let archive_place = self.archive_place();
        // One of the same name goes away now, so a build that fails leaves no older archive that looks
        // like its own.
        if let Some(place) = &archive_place {
            system
                .remove_file(place)
                .map_err(|_| cannot_replace_archive())?;
        }
        let out = OutFolder::make(system, self.place.clone(), self.shown.clone())?;
        let made = self.make(&out, archive_place.as_deref(), parts);
        if !out.discard_work() {
            self.request.warn(&format!(
                "note: {} cannot be removed, perhaps because a program in it still runs; delete it once \
                 that has ended",
                out.shown_work()
            ));
        }
        made?;
        Ok(self.place.join(self.name))
    }

    /// The archive's place, beside the folder.
    fn archive_place(&self) -> Option<PathBuf> {
        let archive = self.archive.as_ref()?;
        Some(self.place.with_file_name(&archive.file))
    }

    fn make(
        &self,
        out: &OutFolder<'_>,
        archive_place: Option<&Path>,
        parts: &dyn Parts,
    ) -> Result<(), Failure> {
        let request = self.request;
        let system = request.system;
        let program = out.path.join(self.name);
        out.take_program(&self.built.path, &program)?;
        let runs_on = parts.check(&program)?;
        request.say("ok program")?;
        if request.is_release() {
            warn_of_machine_paths(request, self.app, &program)?;
        }
        parts.fill(out)?;
        let size = system
            .file_size(&program)
            .map_err(|_| Failure::step_failed("the program's size cannot be read"))?;
        if let Some(archive) = &self.archive {
            parts.pack(&archive.tar, out, &archive.name, &archive.file)?;
            request.say("ok archive")?;
        }
        out.place()?;
        if let (Some(archive), Some(place)) = (&self.archive, archive_place) {
            rename_when_free(system, &out.work.join(&archive.file), place).map_err(|_| {
                Failure::step_failed(format!(
                    "the new archive cannot be put beside {}, perhaps because another program holds it \
                     open; the folder is the new one, so build again for the archive",
                    self.shown
                ))
            })?;
        }
        request.say(&format!("size: {size} bytes"))?;
        if let Some(line) = runs_on.filter(|_| request.is_release()) {
            request.say(&line)?;
        }
        let place = self.place.join(self.name);
        request.say(&format!("APP: {}", place.display()))?;
        if let Some(line) = parts.advice() {
            request.say(&line)?;
        }
        match archive_place {
            Some(place) => request.say(&format!("ARCHIVE: {}", place.display())),
            None => Ok(()),
        }
    }
}

fn cannot_replace_archive() -> Failure {
    Failure::step_failed("the archive of an earlier build cannot be replaced")
}

/// Whether this build makes an archive: a release that is handed on.
pub(super) fn packs(request: &Request<'_>) -> bool {
    request.is_release() && request.purpose == Purpose::Ship
}

/// Runs the tar `invocation` on the terminal; whether it packed.
pub(super) fn run_tar(request: &Request<'_>, invocation: &Invocation) -> bool {
    announce(invocation, request.verbose);
    request
        .system
        .stream(invocation)
        .is_ok_and(|status| status.succeeded())
}

/// A release program should not name the folders of the machine that built it. A warning, since C
/// code of a dependency can write its own path where no setting of the app reaches it.
fn warn_of_machine_paths(
    request: &Request<'_>,
    app: &DesktopApp,
    program: &Path,
) -> Result<(), Failure> {
    let folders = machine_paths::folders(request.system, &[&app.folder]);
    let found = BinaryFile::open(request.system, program)
        .and_then(|file| machine_paths::holds_any(&file, &folders))
        .map_err(|_| Failure::step_failed("the program cannot be read"))?;
    if found {
        request.warn(
            "warning: the program holds a path of this machine (your home folder, Cargo's, rustup's \
             or the app's), and so perhaps your user name. trim-paths = \"object\" under [profile.release] in \
             the app's Cargo.toml takes out the ones Rust writes",
        );
    }
    Ok(())
}

/// The refusal of a program the reader could not read.
pub(super) fn unread(error: crate::binary::BinaryError) -> Failure {
    Failure::step_failed(format!("the program cannot be checked: {error}"))
}
