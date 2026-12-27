//! `framebind build linux` and `build windows`, `framebind run linux` and `run windows`: builds an app
//! made by `framebind create` for the system the tool runs on, checks the program it ships and starts
//! it.
//!
//! The build reads only `framebind-desktop.properties` (through `project::desktop::read_desktop`,
//! which checks every value) and the app's Cargo files, so an app whose Android or Apple half is
//! broken still builds. What can be refused without a tool is refused first.
//!
//! The parts both systems share are in `route` (the app, cargo's build of its program, the folder that
//! ships), `ship` (the steps from cargo's program to that folder and the archive) and `launch` (the start,
//! the exit codes and the check run). The search for the builder's folders in a release is
//! `crate::machine_paths`, which the Apple routes use too.
//! What is Linux's own is in `linux` and `entry`, what is Windows' in `windows` and [`resources`].

mod entry;
mod launch;
mod linux;
pub(crate) mod resources;
mod route;
mod ship;
mod windows;

#[cfg(test)]
mod tests;

use crate::arguments::{BuildOptions, Platform, RunOptions};
use crate::exit::Failure;
use crate::output::Terminal;
use crate::system::System;
use route::{Built, Purpose, Request};

/// Builds the app for the platform the options name and prints where it is.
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

/// The build of the platform `request` names.
fn build(request: &Request<'_>) -> Result<Built, Failure> {
    match request.options.platform {
        Platform::Windows => windows::build(request),
        _ => linux::build(request),
    }
}

/// Builds the app and starts it, or makes its check run with `--check`.
pub(crate) fn run_app(
    options: &RunOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<(), Failure> {
    launch::run(options, verbose, system, &Terminal)
}
