//! `framebind run ios`, `ios-sim` and `mac`: builds the app through `build_app` (the build's own
//! checks and `ok` lines), then runs it. Everything that can be refused without building is
//! refused first, with exit 2 and a fix line: the OS, a missing tool, an ad-hoc iPhone build, no
//! device named, no booted simulator.
//!
//! The run reads only what the Apple build reads (`framebind-apple.properties` and the app's
//! Cargo files) and `--device`; it never reads `ANDROID_SERIAL` or an Android file. It never
//! boots a simulator, installs a runtime, pairs a device or changes a setting of one. A device
//! or simulator name is never printed in a sentence (`-v` shows each command line, as Android's
//! `run` does), and an identity or a profile is passed on to the build unchanged.
//!
//! The build is always run, never skipped for an earlier bundle: it empties and writes its own
//! route folder, `cargo` does nothing when nothing changed, and a test of whether a bundle is
//! current would be a guess that could start an old app.
//!
//! The Mac run is in `mac`, the simulator's in `simulator` and the iPhone's in `device`.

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

/// The log subsystem the shell's `Logger` writes under (`HostLog.swift`).
const HOST_SUBSYSTEM: &str = "dev.framebind.host";

/// Builds the app and runs it on the platform the options name.
pub(crate) fn run(options: &RunOptions, verbose: bool, system: &dyn System) -> Result<(), Failure> {
    launch(options, verbose, system, &Terminal)
}

/// [`run`] with the lines it prints going to `console`.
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

/// One run: the options, the port and where the lines go.
struct Run<'a> {
    options: &'a RunOptions,
    verbose: bool,
    system: &'a dyn System,
    console: &'a dyn Console,
}

impl Run<'_> {
    /// The build of the run's platform, signed as the options say.
    fn build(&self) -> Result<Built, Failure> {
        build_app(
            &self.options.build_options(),
            self.verbose,
            self.system,
            self.console,
        )
    }

    /// Prints `text` and a line feed on standard output.
    fn say(&self, text: &str) -> Result<(), Failure> {
        self.console.out(&format!("{text}\n"))
    }

    /// Prints `invocation`'s command line on standard error when `-v` was given.
    fn announce(&self, invocation: &Invocation) {
        if self.verbose {
            self.console
                .err(&format!("{}\n", invocation.command_line()));
        }
    }

    /// The path of the Mac tool `name`, or exit 2 naming it, before any tool runs.
    fn tool(&self, name: &'static str) -> Result<PathBuf, Failure> {
        let tools = Tools::find(self.system, &[name])?;
        Ok(tools.path(name).to_path_buf())
    }

    /// Runs `invocation` on the terminal with no standard input, until it ends.
    fn stream(&self, invocation: &Invocation, tool: &str) -> Result<Status, Failure> {
        self.announce(invocation);
        self.system
            .stream(invocation)
            .map_err(|_| Failure::step_failed(format!("{tool} cannot be run")))
    }

    /// [`Run::stream`] for the call that runs until Ctrl-C or the app's end, under the guard of
    /// `System::supervise`: a signal to the tool alone ends it too.
    fn supervise(&self, invocation: &Invocation, tool: &str) -> Result<Status, Failure> {
        self.announce(invocation);
        self.system
            .supervise(invocation)
            .map_err(|_| Failure::step_failed(format!("{tool} cannot be run")))
    }
}

/// The arguments of `log stream` for the app `process`: the lines the shell logs, at the level it
/// logs them (the shell uses `info`, which `log stream` hides by default), in one process.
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
