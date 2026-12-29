//! `framebind build` and `framebind run` for Linux and Windows. An app is built on the system it is
//! for.
//!
//! `route` finds the app, builds the program and holds the folder that ships. `ship` takes the
//! program from cargo to that folder and the archive. `signing` signs a release. `launch` starts it.
//! `linux` and `windows` hold what differs.
//!
//! Only `framebind-desktop.properties` and the Cargo files are read, so an app with a broken
//! Android or Apple half still builds.

mod entry;
mod launch;
mod linux;
pub(crate) mod resources;
mod route;
mod ship;
mod signing;
mod windows;

#[cfg(test)]
mod tests;

use crate::arguments::{BuildOptions, Platform, RunOptions};
use crate::exit::Failure;
use crate::output::Terminal;
use crate::system::System;
use route::{Built, Purpose, Request};

pub(crate) fn run(
    options: &BuildOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<(), Failure> {
    let request = Request {
        options,
        purpose: Purpose::Ship,
        verbose,
        system,
        console: &Terminal,
    };
    build(&request).map(drop)
}

fn build(request: &Request<'_>) -> Result<Built, Failure> {
    match request.options.platform {
        Platform::Windows => windows::build(request),
        _ => linux::build(request),
    }
}

/// Builds the app and starts it.
pub(crate) fn run_app(
    options: &RunOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<(), Failure> {
    launch::run(options, verbose, system, &Terminal)
}
