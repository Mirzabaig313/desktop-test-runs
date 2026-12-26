//! The Rust targets a build needs are installed, checked before cargo runs, so a missing one is named
//! with its fix and not left to cargo's own error.
//!
//! The list is `rustup target list --installed --toolchain <the pinned version>`, as `doctor`
//! reads it. A machine without `rustup`, or a list that fails, is not refused here: cargo's error
//! follows and its sentence names `framebind doctor --fix`.

use super::workspace::Workspace;
use crate::exit::Failure;
use crate::pins::RUST_VERSION;
use crate::system::{Invocation, System};
use crate::tools::{self, rust_probe};

/// Refuses the first of `wanted` that rustup does not list as installed: exit 2. `announce` prints the
/// command line as the caller prints its own.
pub(crate) fn check_installed(
    system: &dyn System,
    announce: &dyn Fn(&Invocation),
    workspace: &Workspace<'_>,
    wanted: &[&str],
) -> Result<(), Failure> {
    let Some(rustup) = tools::rustup(system, Some(workspace.cargo)) else {
        return Ok(());
    };
    let invocation = rust_probe(system, &rustup, workspace.folder).args([
        "target",
        "list",
        "--installed",
        "--toolchain",
        RUST_VERSION,
    ]);
    announce(&invocation);
    let Some(listed) = system
        .run(&invocation)
        .ok()
        .filter(|captured| captured.status.succeeded())
    else {
        return Ok(());
    };
    let installed = listed.output_lines();
    for target in wanted {
        if !installed.iter().any(|line| line.trim() == *target) {
            return Err(Failure::setup(format!(
                "the Rust target {target} is not installed for {RUST_VERSION}; run framebind \
                 doctor --fix to install it"
            )));
        }
    }
    Ok(())
}
