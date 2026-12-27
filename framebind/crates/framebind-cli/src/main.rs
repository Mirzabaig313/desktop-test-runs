//! The `framebind` tool: creates, checks, builds and runs a Framebind app, by running the
//! developer's own tools (cargo, rustup, Gradle, adb). It keeps no log file and sends nothing
//! anywhere except through the tools it runs.

#![forbid(unsafe_code)]

mod add;
mod apk;
mod apple;
mod arguments;
mod binary;
mod cargo_report;
mod create;
mod desktop;
mod device;
mod doctor;
mod exit;
mod machine_paths;
mod output;
mod pins;
mod project;
mod run;
mod system;
mod tools;

use std::process::ExitCode;

use arguments::{Action, Command, Platform, Request};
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
        Command::Build(options) if options.platform == Platform::Android => {
            apk::run(&options, verbose, system)
        }
        Command::Build(options)
            if matches!(options.platform, Platform::Linux | Platform::Windows) =>
        {
            desktop::run(&options, verbose, system)
        }
        Command::Build(options) => apple::run(&options, verbose, system),
        Command::Run(options) if options.platform == Platform::Android => {
            run::run(&options, verbose, system)
        }
        Command::Run(options)
            if matches!(options.platform, Platform::Linux | Platform::Windows) =>
        {
            desktop::run_app(&options, verbose, system)
        }
        Command::Run(options) => apple::run_app(&options, verbose, system),
        Command::Add(options) => add::run(&options, verbose, system),
    }
}
