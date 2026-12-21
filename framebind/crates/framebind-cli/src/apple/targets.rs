//! The Rust targets a route builds for are installed, checked before cargo runs, so a missing one
//! is named with its fix and not left to cargo's own error.
//!
//! The list is `rustup target list --installed --toolchain <the pinned version>`, as `doctor`
//! reads it. A machine without `rustup`, or a list that fails, is not refused here: cargo's error
//! follows and its sentence names `framebind doctor --fix`.

use super::steps::Build;
use crate::exit::Failure;
use crate::pins::RUST_VERSION;
use crate::tools::{self, rust_probe};

/// Refuses the first of `wanted` that rustup does not list as installed: exit 2.
pub(super) fn check_installed(build: &Build<'_>, wanted: &[&str]) -> Result<(), Failure> {
    let Some(rustup) = tools::rustup(build.system, Some(build.tools.path("cargo"))) else {
        return Ok(());
    };
    let invocation = rust_probe(build.system, &rustup, &build.folder).args([
        "target",
        "list",
        "--installed",
        "--toolchain",
        RUST_VERSION,
    ]);
    build.announce(&invocation);
    let Some(listed) = build
        .system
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
