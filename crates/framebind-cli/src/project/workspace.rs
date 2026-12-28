//! The app's Cargo workspace, and the lock and the crates a build needs in it.

use std::path::Path;

use crate::exit::Failure;
use crate::system::{System, announce};
use crate::tools::rust_probe;

const CARGO_TOML: &str = "Cargo.toml";
const CARGO_LOCK: &str = "Cargo.lock";

pub(crate) struct Workspace<'a> {
    pub(crate) cargo: &'a Path,
    pub(crate) folder: &'a Path,
    /// How a message names the folder. Never its path.
    pub(crate) place: &'a str,
}

/// Whether cargo finds a manifest from `folder`: in it or above.
pub(crate) fn has_manifest(system: &dyn System, folder: &Path) -> bool {
    let mut folders = folder.ancestors();
    folders.any(|at| system.is_file(&at.join(CARGO_TOML)))
}

/// Whether the app's workspace has a lock.
///
/// Cargo keeps it beside the workspace's manifest, which can be above the app. Only cargo knows
/// which one that is (`exclude`, `package.workspace`), so it is asked when the app's own folder
/// has no lock. It then reads manifests only.
fn has_lock(
    system: &dyn System,
    verbose: bool,
    workspace: &Workspace<'_>,
) -> Result<bool, Failure> {
    if system.is_file(&workspace.folder.join(CARGO_LOCK)) {
        return Ok(true);
    }
    let arguments = ["locate-project", "--workspace", "--message-format", "plain"];
    let invocation = rust_probe(system, workspace.cargo, workspace.folder).args(arguments);
    announce(&invocation, verbose);
    let captured = system
        .capture_output(&invocation)
        .map_err(|_| Failure::step_failed("cargo cannot be run"))?;
    let output = String::from_utf8_lossy(&captured.output);
    let root = Path::new(output.trim()).parent();
    match root {
        Some(root) if captured.status.succeeded() => Ok(system.is_file(&root.join(CARGO_LOCK))),
        _ => Err(Failure::step_failed(format!(
            "cargo locate-project failed in {}; its error is above",
            workspace.place
        ))),
    }
}

/// Makes the lock when there is none and fetches the crates, for `target` alone when one is given.
pub(crate) fn lock_and_fetch(
    system: &dyn System,
    verbose: bool,
    workspace: &Workspace<'_>,
    target: Option<&str>,
) -> Result<(), Failure> {
    if !has_lock(system, verbose, workspace)? {
        cargo_step(system, verbose, workspace, &["generate-lockfile"])?;
    }
    let mut fetch = vec!["fetch", "--locked"];
    if let Some(target) = target {
        fetch.extend(["--target", target]);
    }
    cargo_step(system, verbose, workspace, &fetch)
}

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
