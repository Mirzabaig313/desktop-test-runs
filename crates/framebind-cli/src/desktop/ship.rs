//! Takes the program cargo built to the folder that ships: copies it, checks it, packs a release
//! and puts both in place. [`Parts`] holds what differs between the systems.

use std::path::{Path, PathBuf};

use super::route::{DesktopApp, OutFolder, Purpose, Request, rename_when_free};
use crate::binary::BinaryFile;
use crate::cargo_report::Program;
use crate::exit::Failure;
use crate::machine_paths;
use crate::system::{Invocation, announce};

pub(super) trait Parts {
    /// Checks the program in the folder that ships. The line it returns says where a release runs.
    fn check(&self, program: &Path) -> Result<Option<String>, Failure>;

    /// Adds what ships beside the program.
    fn fill(&self, _out: &OutFolder<'_>) -> Result<(), Failure> {
        Ok(())
    }

    /// Signs the program in the folder that ships, where the system checks a program's signature.
    /// Called for `--sign`.
    fn sign_program(&self, _program: &Path) -> Result<(), Failure> {
        Ok(())
    }

    /// Packs the folder as `file` in the work folder. Inside the archive it is called `name`.
    fn pack(&self, tar: &Path, out: &OutFolder<'_>, name: &str, file: &str) -> Result<(), Failure>;

    /// Writes the signature of the packed `file` beside it, as `signature` in the work folder.
    /// Called for `--sign` when the archive has one.
    fn sign_archive(
        &self,
        _out: &OutFolder<'_>,
        _file: &str,
        _signature: &str,
    ) -> Result<(), Failure> {
        Ok(())
    }

    /// What the developer has to know to use the result.
    fn advice(&self) -> Option<String> {
        None
    }
}

/// The archive of a release. `file` is `name` with the extension.
pub(super) struct Archive {
    pub(super) tar: PathBuf,
    pub(super) name: String,
    pub(super) file: String,
    /// The file name of the archive's own signature. `None` where the program is signed instead.
    pub(super) signature: Option<String>,
}

/// One build, after cargo made the program.
pub(super) struct Shipment<'a> {
    pub(super) request: &'a Request<'a>,
    pub(super) app: &'a DesktopApp,
    pub(super) built: &'a Program,
    /// The program's file name.
    pub(super) name: &'a str,
    /// The folder that ships.
    pub(super) place: PathBuf,
    /// That folder as messages name it, relative to the app.
    pub(super) shown: String,
    pub(super) archive: Option<Archive>,
}

impl Shipment<'_> {
    /// Runs every step and returns the program's path.
    pub(super) fn ship(self, parts: &dyn Parts) -> Result<PathBuf, Failure> {
        let system = self.request.system;
        // Removed first, so a build that fails does not leave an older archive beside it. A signed
        // build removes it once everything is signed: a signature can fail for a reason that has
        // nothing to do with the app, such as a timestamp server that does not answer.
        if !self.is_signed() {
            self.remove_old_archive()?;
        }
        let out = OutFolder::make(system, self.place.clone(), self.shown.clone())?;
        let made = self.make(&out, parts);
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

    fn is_signed(&self) -> bool {
        self.request.options.sign.is_some()
    }

    /// Removes the archive of an earlier build, and before it its signature, which must never lie
    /// beside another archive.
    fn remove_old_archive(&self) -> Result<(), Failure> {
        let Some(archive) = &self.archive else {
            return Ok(());
        };
        for file in archive.signature.iter().chain([&archive.file]) {
            self.request
                .system
                .remove_file(&self.place.with_file_name(file))
                .map_err(|_| cannot_replace_archive())?;
        }
        Ok(())
    }

    fn make(&self, out: &OutFolder<'_>, parts: &dyn Parts) -> Result<(), Failure> {
        let request = self.request;
        let system = request.system;
        let program = out.path.join(self.name);
        out.take_program(&self.built.path, &program)?;
        let runs_on = parts.check(&program)?;
        request.say("ok program")?;
        if request.is_release() {
            warn_of_machine_paths(request, self.app, &program)?;
        }
        if self.is_signed() {
            parts.sign_program(&program)?;
        }
        parts.fill(out)?;
        if let Some(assets) = &self.app.assets {
            assets.copy_into(system, &out.path, &self.shown)?;
            request.say("ok assets")?;
        }
        let size = system
            .file_size(&program)
            .map_err(|_| Failure::step_failed("the program's size cannot be read"))?;
        if let Some(archive) = &self.archive {
            parts.pack(&archive.tar, out, &archive.name, &archive.file)?;
            request.say("ok archive")?;
        }
        let signature = self.signature();
        if let (Some(archive), Some(signature)) = (&self.archive, signature) {
            parts.sign_archive(out, &archive.file, signature)?;
        }
        // In every build: another one of this app may have ended meanwhile, and its signature must not
        // stay beside this archive.
        self.remove_old_archive()?;
        out.place()?;
        let archive_file = self.archive.as_ref().map(|archive| archive.file.as_str());
        for file in archive_file.into_iter().chain(signature) {
            self.place_beside(out, file)?;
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
        for (word, file) in [("ARCHIVE", archive_file), ("SIGNATURE", signature)] {
            if let Some(file) = file {
                let place = self.place.with_file_name(file);
                request.say(&format!("{word}: {}", place.display()))?;
            }
        }
        Ok(())
    }

    /// The file name of the archive's signature, when this build writes one.
    fn signature(&self) -> Option<&str> {
        let archive = self.archive.as_ref().filter(|_| self.is_signed())?;
        archive.signature.as_deref()
    }

    /// Moves `file` from the work folder to its place beside the folder that ships.
    fn place_beside(&self, out: &OutFolder<'_>, file: &str) -> Result<(), Failure> {
        let place = self.place.with_file_name(file);
        rename_when_free(self.request.system, &out.work.join(file), &place).map_err(|_| {
            Failure::step_failed(format!(
                "the new archive cannot be put beside {}, perhaps because another program holds it \
                 open; the folder is the new one, so build again for the archive",
                self.shown
            ))
        })
    }
}

fn cannot_replace_archive() -> Failure {
    Failure::step_failed("the archive of an earlier build cannot be replaced")
}

/// Whether this build makes an archive.
pub(super) fn packs(request: &Request<'_>) -> bool {
    request.is_release() && request.purpose == Purpose::Ship
}

/// Returns whether tar succeeded.
pub(super) fn run_tar(request: &Request<'_>, invocation: &Invocation) -> bool {
    announce(invocation, request.verbose);
    request
        .system
        .stream(invocation)
        .is_ok_and(|status| status.succeeded())
}

/// Warns when a release names folders of this machine. No error, since C code of a dependency can
/// write its own path where no setting of the app reaches it.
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

/// The error for a program that could not be read.
pub(super) fn unread(error: crate::binary::BinaryError) -> Failure {
    Failure::step_failed(format!("the program cannot be checked: {error}"))
}
