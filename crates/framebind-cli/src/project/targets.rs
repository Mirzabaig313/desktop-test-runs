//! Checks before cargo runs that the Rust targets of a build are installed, for a message that
//! names the fix.
//!
//! Without `rustup`, or when it fails, nothing is refused here and cargo reports what is missing.

use super::workspace::Workspace;
use crate::exit::Failure;
use crate::pins::RUST_VERSION;
use crate::system::{Invocation, System};
use crate::tools::{self, rust_probe};

/// Refuses the first of `wanted` that is not installed for the pinned toolchain.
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
