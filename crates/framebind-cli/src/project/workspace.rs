//! What a build runs in the app's Cargo workspace before its own step: the lock when there is none, and
//! the crates it names.

use std::path::Path;

use crate::exit::Failure;
use crate::system::{System, announce};
use crate::tools::rust_probe;

const CARGO_LOCK: &str = "Cargo.lock";

/// The app's workspace as a cargo step sees it.
pub(crate) struct Workspace<'a> {
    pub(crate) cargo: &'a Path,
    pub(crate) folder: &'a Path,
    /// The folder as a refusal names it, never its path.
    pub(crate) place: &'a str,
}

/// `cargo generate-lockfile` when the workspace has no lock, then `cargo fetch --locked`, for
/// `target` alone when one is given.
pub(crate) fn lock_and_fetch(
    system: &dyn System,
    verbose: bool,
    workspace: &Workspace<'_>,
    target: Option<&str>,
) -> Result<(), Failure> {
    if !system.is_file(&workspace.folder.join(CARGO_LOCK)) {
        cargo_step(system, verbose, workspace, &["generate-lockfile"])?;
    }
    let mut fetch = vec!["fetch", "--locked"];
    if let Some(target) = target {
        fetch.extend(["--target", target]);
    }
    cargo_step(system, verbose, workspace, &fetch)
}

/// Streams `cargo <arguments>` in the workspace with the plugin's cargo environment; a failure
/// is exit 1, cargo's own error being on the terminal.
fn cargo_step(
    system: &dyn System,
    verbose: bool,
    workspace: &Workspace<'_>,
    arguments: &[&str],
) -> Result<(), Failure> {
    let invocation =
        rust_probe(system, workspace.cargo, workspace.folder).args(arguments.iter().copied());
    announce(&invocation, verbose);
    let status = system
        .stream(&invocation)
        .map_err(|_| Failure::step_failed("cargo cannot be run"))?;
    if status.succeeded() {
        return Ok(());
    }
    Err(Failure::step_failed(format!(
        "cargo {} failed in {}; its error is above",
        arguments.join(" "),
        workspace.place
    )))
}
