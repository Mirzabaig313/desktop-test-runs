//! `framebind doctor --fix`: installs what failed rows found missing.
//!
//! It installs three kinds of things, in this order: the pinned Rust toolchain and targets,
//! cargo-ndk, and SDK packages. It never accepts a licence and never installs a JDK, an SDK or
//! rustup.
//!
//! Every argument is a pin or a fixed word. From the machine come only the path of the program and
//! the toolchain that builds cargo-ndk. Commands run in their program's own folder, so no cargo or
//! rustup setting of the app applies.
//!
//! The commands are listed first and run only after `y`. They get no standard input, so none of
//! them can read an answer meant for another prompt. The first failure stops the rest.

use std::path::{Path, PathBuf};

use super::{Check, Level, Report, checks};
use crate::arguments::DoctorOptions;
use crate::exit::Failure;
use crate::pins::{CARGO_NDK_VERSION, RUST_VERSION};
use crate::project::SdkSource;
use crate::system::{Invocation, Os, System, announce};
use crate::tools::{check_batch_argument, own_folder, rust_probe};

/// Takes each text to print: standard output, or a test's buffer.
pub(super) type Printer<'a> = &'a mut dyn FnMut(&str) -> Result<(), Failure>;

/// What `--fix` can install for a row. The checks set one only when the tool that installs it was
/// found and can succeed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Install {
    /// The pinned toolchain, with the targets of the app's platforms.
    Toolchain {
        rustup: PathBuf,
        targets: Vec<&'static str>,
    },
    /// Targets of the pinned toolchain.
    Targets {
        rustup: PathBuf,
        missing: Vec<&'static str>,
    },
    /// `toolchain` builds it. A machine may have no default toolchain.
    CargoNdk { cargo: PathBuf, toolchain: String },
    /// SDK packages by `sdkmanager`'s names. `source` is the setting that named the SDK.
    Packages {
        sdkmanager: PathBuf,
        source: SdkSource,
        names: Vec<String>,
    },
}

const NOTHING_TO_INSTALL: &str = "nothing doctor --fix can install\n";
const LISTING: &str = "framebind doctor --fix runs these commands, in order:\n";
const QUESTION: &str = "Run these commands? [y/N] ";
const NOT_RUN: &str = "no command was run\n";
const AGAIN: &str = "\nThe checks, run again:\n";
const FROM_ANDROID_HOME: &str = "sdkmanager is the one in the SDK that ANDROID_HOME names\n";
const FROM_SDK_DIR: &str =
    "sdkmanager is the one in the SDK that sdk.dir in the app's local.properties names\n";
const LICENCES_FIRST: &str = "the missing SDK packages need the licences first: run sdkmanager \
                              --licenses, then framebind doctor --fix again\n";

/// A command, and how the listing shows it.
struct Step {
    invocation: Invocation,
    shown: String,
}

/// Lists the commands, asks, runs them and checks again.
pub(super) fn run(
    report: &Report,
    options: &DoctorOptions,
    verbose: bool,
    system: &dyn System,
    print: Printer<'_>,
) -> Result<(), Failure> {
    let steps = plan(system, report)?;
    if steps.is_empty() {
        print(&format!("{NOTHING_TO_INSTALL}{}", notes(report)))?;
        return report.verdict();
    }
    print(&format!("{}{}", listing(&steps), notes(report)))?;
    print(QUESTION)?;
    match system.read_line() {
        Ok(Some(answer)) if is_yes(&answer) => {}
        Ok(Some(_)) => {
            print(NOT_RUN)?;
            return report.verdict();
        }
        // There was no answer, so the cursor is still behind the question.
        Ok(None) | Err(_) => {
            print(&format!("\n{NOT_RUN}"))?;
            return report.verdict();
        }
    }
    for step in &steps {
        run_step(system, verbose, step, print)?;
    }
    print(AGAIN)?;
    let again = checks::report(system, verbose, options.offline)?;
    print(&again.render())?;
    again.verdict()
}

/// The lines below the listing: which `sdkmanager` runs, and that the licences come first.
fn notes(report: &Report) -> String {
    let mut text = String::new();
    let source = report.rows.iter().find_map(|row| match &row.install {
        Some(Install::Packages { source, .. }) => Some(*source),
        _ => None,
    });
    match source {
        Some(SdkSource::AndroidHome) => text.push_str(FROM_ANDROID_HOME),
        Some(SdkSource::LocalProperties) => text.push_str(FROM_SDK_DIR),
        None => {}
    }
    if failed(report, Check::Packages) && failed(report, Check::Licences) {
        text.push_str(LICENCES_FIRST);
    }
    text
}

fn failed(report: &Report, check: Check) -> bool {
    report
        .rows
        .iter()
        .any(|row| row.check == check && row.level == Level::Fail)
}

fn is_yes(answer: &str) -> bool {
    matches!(answer, "y" | "Y")
}

/// The commands for the whole report, by kind and not by row. SDK packages come last, so a failure
/// there does not stop a Rust target.
fn plan(system: &dyn System, report: &Report) -> Result<Vec<Step>, Failure> {
    let mut steps = Vec::new();
    for install in by_kind(report) {
        for invocation in invocations(system, &install)? {
            let shown = shown(&invocation);
            steps.push(Step {
                invocation: invocation.without_input(),
                shown,
            });
        }
    }
    Ok(steps)
}

/// Sorted by kind, with the targets of all rows in one command.
fn by_kind(report: &Report) -> Vec<Install> {
    let mut installs: Vec<Install> = report
        .rows
        .iter()
        .filter_map(|row| row.install.clone())
        .collect();
    installs.sort_by_key(|install| match install {
        Install::Toolchain { .. } | Install::Targets { .. } => 0,
        Install::CargoNdk { .. } => 1,
        Install::Packages { .. } => 2,
    });
    let mut joined: Vec<Install> = Vec::new();
    for install in installs {
        let Install::Targets { missing, .. } = &install else {
            joined.push(install);
            continue;
        };
        let earlier = joined.iter_mut().find_map(|kept| match kept {
            Install::Targets { missing: kept, .. } => Some(kept),
            _ => None,
        });
        match earlier {
            Some(kept) => kept.extend(missing.iter().copied()),
            None => joined.push(install),
        }
    }
    joined
}

fn invocations(system: &dyn System, install: &Install) -> Result<Vec<Invocation>, Failure> {
    let invocations = match install {
        Install::Toolchain { rustup, targets } => toolchain_install(system, rustup, targets),
        Install::Targets { rustup, missing } => vec![target_add(system, rustup, missing)],
        Install::CargoNdk { cargo, toolchain } => vec![cargo_ndk_install(system, cargo, toolchain)],
        Install::Packages {
            sdkmanager, names, ..
        } => vec![package_install(system, sdkmanager, names)?],
    };
    Ok(invocations)
}

/// [`rust_probe`] keeps `cargo install` from downloading a toolchain that the listing does not
/// show.
fn rust_command(system: &dyn System, program: &Path, arguments: &[&str]) -> Invocation {
    rust_probe(system, program, own_folder(program)).args(arguments.iter().copied())
}

fn cargo_ndk_install(system: &dyn System, cargo: &Path, toolchain: &str) -> Invocation {
    rust_command(
        system,
        cargo,
        &[
            "install",
            "cargo-ndk",
            "--version",
            CARGO_NDK_VERSION,
            "--locked",
        ],
    )
    .set("RUSTUP_TOOLCHAIN", toolchain)
}

/// The pinned toolchain, then `targets`.
fn toolchain_install(system: &dyn System, rustup: &Path, targets: &[&str]) -> Vec<Invocation> {
    let mut commands = vec![rust_command(
        system,
        rustup,
        &["toolchain", "install", RUST_VERSION],
    )];
    if !targets.is_empty() {
        commands.push(target_add(system, rustup, targets));
    }
    commands
}

fn target_add(system: &dyn System, rustup: &Path, targets: &[&str]) -> Invocation {
    rust_command(
        system,
        rustup,
        &["target", "add", "--toolchain", RUST_VERSION],
    )
    .args(targets.iter().copied())
}

/// On Windows `sdkmanager` is a batch file, so its path and its arguments are checked before
/// anything is listed.
pub(super) fn package_install(
    system: &dyn System,
    sdkmanager: &Path,
    names: &[String],
) -> Result<Invocation, Failure> {
    if system.os() == Os::Windows {
        check_batch_argument(sdkmanager.as_os_str())
            .map_err(|refusal| refusal.machine_path("the Android SDK"))?;
        for name in names {
            check_batch_argument(name.as_ref()).map_err(|_| {
                Failure::setup(
                    "an SDK package name holds a character a batch file cannot take safely",
                )
            })?;
        }
    }
    Ok(Invocation::new(sdkmanager, own_folder(sdkmanager)).args(names))
}

/// The command without the program's folder. An argument with `;` or a blank is quoted.
fn shown(invocation: &Invocation) -> String {
    let mut line = invocation
        .program()
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    for argument in invocation.arguments() {
        let text = argument.to_string_lossy();
        line.push(' ');
        if text.contains([';', ' ']) {
            line.push('"');
            line.push_str(&text);
            line.push('"');
        } else {
            line.push_str(&text);
        }
    }
    line
}

fn listing(steps: &[Step]) -> String {
    let mut text = LISTING.to_owned();
    for step in steps {
        text.push_str(&format!("  {}\n", step.shown));
    }
    text
}

/// Runs one command on the terminal.
fn run_step(
    system: &dyn System,
    verbose: bool,
    step: &Step,
    print: Printer<'_>,
) -> Result<(), Failure> {
    print(&format!("running: {}\n", step.shown))?;
    announce(&step.invocation, verbose);
    match system.stream(&step.invocation) {
        Ok(status) if status.succeeded() => Ok(()),
        Ok(_) => Err(Failure::step_failed(format!(
            "{} failed; its error is above, and the commands after it did not run",
            step.shown
        ))),
        Err(_) => Err(Failure::step_failed(format!(
            "{} cannot be run; the commands after it did not run",
            step.shown
        ))),
    }
}
