//! `framebind run ios`, `ios-sim` and `mac`: builds the app and starts it.
//!
//! What can be refused is refused before the build. A run never boots a simulator, installs a
//! runtime or changes a device. It always builds: cargo does nothing when nothing changed.

mod device;
mod mac;
mod simulator;

#[cfg(test)]
pub(super) use simulator::booted_simulators;

use std::path::PathBuf;

use super::steps::Tools;
use super::{Built, NEEDS_A_MAC, build_app};
use crate::arguments::{Platform, RunOptions};
use crate::exit::Failure;
use crate::output::{Console, Terminal};
use crate::system::{Invocation, Os, Status, System};

/// The subsystem of the shell's log (`HostLog.swift`).
const HOST_SUBSYSTEM: &str = "dev.framebind.host";

pub(crate) fn run(options: &RunOptions, verbose: bool, system: &dyn System) -> Result<(), Failure> {
    launch(options, verbose, system, &Terminal)
}

/// [`run`] with the console given, for tests.
pub(super) fn launch(
    options: &RunOptions,
    verbose: bool,
    system: &dyn System,
    console: &dyn Console,
) -> Result<(), Failure> {
    if system.os() != Os::MacOs {
        return Err(Failure::setup(NEEDS_A_MAC));
    }
    let run = Run {
        options,
        verbose,
        system,
        console,
    };
    match options.platform {
        Platform::Mac => mac::run(&run),
        Platform::IosSim => simulator::run(&run),
        Platform::Ios => device::run(&run),
        Platform::Android => unreachable!("an Android run goes to the run module"),
        Platform::Linux | Platform::Windows => {
            unreachable!("a desktop run goes to the desktop module")
        }
    }
}

struct Run<'a> {
    options: &'a RunOptions,
    verbose: bool,
    system: &'a dyn System,
    console: &'a dyn Console,
}

impl Run<'_> {
    /// Builds the app with the run's options.
    fn build(&self) -> Result<Built, Failure> {
        build_app(
            &self.options.build_options(),
            self.verbose,
            self.system,
            self.console,
        )
    }

    fn say(&self, text: &str) -> Result<(), Failure> {
        self.console.out(&format!("{text}\n"))
    }

    fn announce(&self, invocation: &Invocation) {
        if self.verbose {
            self.console
                .err(&format!("{}\n", invocation.command_line()));
        }
    }

    /// The path of a tool, or an error that names it.
    fn tool(&self, name: &'static str) -> Result<PathBuf, Failure> {
        let tools = Tools::find(self.system, &[name])?;
        Ok(tools.path(name).to_path_buf())
    }

    /// Runs a tool on the terminal without standard input.
    fn stream(&self, invocation: &Invocation, tool: &str) -> Result<Status, Failure> {
        self.announce(invocation);
        self.system
            .stream(invocation)
            .map_err(|_| Failure::step_failed(format!("{tool} cannot be run")))
    }

    /// As [`Run::stream`], but the tool also ends when only `framebind` is killed
    /// ([`System::supervise`]).
    fn supervise(&self, invocation: &Invocation, tool: &str) -> Result<Status, Failure> {
        self.announce(invocation);
        self.system
            .supervise(invocation)
            .map_err(|_| Failure::step_failed(format!("{tool} cannot be run")))
    }
}

/// The shell logs at the level `info`, which `log stream` hides unless asked.
fn log_stream_arguments(process: &str) -> Vec<String> {
    let predicate = format!("subsystem == \"{HOST_SUBSYSTEM}\" AND process == \"{process}\"");
    [
        "stream",
        "--level",
        "info",
        "--style",
        "compact",
        "--predicate",
    ]
    .into_iter()
    .map(str::to_owned)
    .chain([predicate])
    .collect()
}
