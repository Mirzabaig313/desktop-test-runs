//! The `framebind` tool: creates, checks, builds and runs a Framebind app, by running the
//! developer's own tools (cargo, rustup, Gradle, adb). It keeps no log file and sends nothing
//! anywhere except through the tools it runs.

#![forbid(unsafe_code)]

mod apk;
mod arguments;
mod create;
mod device;
mod doctor;
mod exit;
mod output;
mod pins;
mod project;
mod system;
mod tools;

use std::process::ExitCode;

use arguments::{Action, Command, Request};
use exit::{Failure, Outcome};
use system::{RealSystem, System};

fn main() -> ExitCode {
    let outcome = match arguments::parse(std::env::args_os().skip(1)).and_then(run) {
        Ok(()) => Outcome::Done,
        Err(failure) => {
            report(&failure);
            failure.outcome()
        }
    };
    outcome.into()
}

/// Writes a failure's sentence, and the usage line under a refusal of the arguments, to
/// standard error in one write.
fn report(failure: &Failure) {
    let Some(message) = failure.message() else {
        return;
    };
    let text = if failure.outcome() == Outcome::BadArguments {
        format!("{message}\n{}\n", arguments::USAGE)
    } else {
        format!("{message}\n")
    };
    output::write_error(&text);
}

fn run(request: Request) -> Result<(), Failure> {
    match request.action {
        Action::Help => output::write_out(arguments::HELP),
        Action::Version => output::write_out(&pins::version_text()),
        Action::Command(command) => dispatch(command, request.verbose, &RealSystem),
    }
}

/// One arm per command. `verbose` is `-v`: each command prints a tool's command line before it
/// runs it (`system::announce`); `system` is the port every command reaches the machine through.
fn dispatch(command: Command, verbose: bool, system: &dyn System) -> Result<(), Failure> {
    match command {
        Command::Doctor(options) => doctor::run(&options, verbose, system),
        Command::Create(options) => create::run(&options, verbose, system),
        Command::Build(options) => apk::run(&options, verbose, system),
        Command::Run(_) => not_in_this_build("run", verbose, system),
        Command::Add(_) => not_in_this_build("add", verbose, system),
    }
}

/// The answer of a command this build does not hold; it takes `dispatch`'s arguments so each
/// arm keeps one form until its command lands.
fn not_in_this_build(command: &str, _verbose: bool, _system: &dyn System) -> Result<(), Failure> {
    Err(Failure::step_failed(format!(
        "framebind {command} is not in this build"
    )))
}
