//! `framebind doctor --fix`: the commands that install what a failed row found missing, of three
//! kinds only, in this order: the pinned Rust toolchain and the missing Rust targets, Android's
//! on a Mac Apple's and on Windows the MSVC one, in one `rustup target add` (`rustup`), cargo-ndk at its pin (`cargo
//! install`), and the missing SDK packages (the `sdkmanager` in the
//! SDK's `cmdline-tools/latest/bin`, which installs into its own SDK, so no `--sdk_root`). Every
//! argument is one of the tool's pins or a fixed word, never a value read from a file or a tool,
//! so nothing the machine holds can put another program or option into a command; only the
//! program's path and the working folder come from the machine.
//!
//! The tool lists every command, with a line naming the setting its SDK came from when it runs
//! `sdkmanager`, and a line saying to accept the licences first when the licence row holds the
//! SDK packages back. It asks once, and runs the commands only after `y` or `Y` (a line's `\r`
//! is dropped); any other answer, the end of input and an input that cannot be read run nothing.
//! Each command runs on the terminal with no standard input, so none of them reads what was
//! typed or piped to the tool, a licence prompt's answer included. The first command that fails
//! stops the rest (exit 1); once all succeed, every check runs again and the run ends as
//! `doctor` does. A licence, a JDK, the SDK, its command-line tools, rustup, cargo and a device
//! are never acted on: their rows keep their printed steps.

use std::path::{Path, PathBuf};

use super::{Check, Level, Report, checks};
use crate::arguments::DoctorOptions;
use crate::exit::Failure;
use crate::pins::{CARGO_NDK_VERSION, RUST_VERSION};
use crate::project::SdkSource;
use crate::system::{Invocation, Os, System, announce};
use crate::tools::{check_batch_argument, rust_probe};

/// Where a line the tool prints goes: standard output, or a test's buffer.
pub(super) type Printer<'a> = &'a mut dyn FnMut(&str) -> Result<(), Failure>;

/// What `--fix` installs for one failed row, with the tool that installs it and the folder it
/// runs in, as the checks found them. The checks set one only when that tool was found, the
/// toolchain and its targets only for the tool's pin (an app's channel of another name keeps
/// its printed step), cargo-ndk only on a toolchain that is installed or is the pin and with
/// cargo in `<home>/.cargo/bin`, and the SDK packages only while the licence row passes. The
/// Rust tools run in the folder the Rust rows checked, where rustup reads an app's
/// `rust-toolchain.toml`; `sdkmanager` runs in the current folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Install {
    /// The pinned toolchain is missing. The targets of the app's platforms (Android's, and on a
    /// Mac Apple's) are installed with it, since a toolchain installed by name has none of them.
    Toolchain {
        rustup: PathBuf,
        folder: PathBuf,
        targets: Vec<&'static str>,
    },
    /// These targets of the pinned toolchain (Android's, on a Mac Apple's, on Windows the MSVC
    /// one) are missing.
    Targets {
        rustup: PathBuf,
        folder: PathBuf,
        missing: Vec<&'static str>,
    },
    /// cargo-ndk is missing beside cargo or of another version. `pinned` is set when the
    /// toolchain the Rust rows checked is the pin: `cargo install` then runs on it
    /// (`RUSTUP_TOOLCHAIN`, the tool's constant), as the cargo-ndk row's probe did, so a machine
    /// with no default toolchain still builds it after the toolchain's own install.
    CargoNdk {
        cargo: PathBuf,
        folder: PathBuf,
        pinned: bool,
    },
    /// These SDK packages, `sdkmanager`'s names built from the pins, are missing or of another
    /// revision. `source` says which setting named the SDK, for the line under the listing.
    Packages {
        sdkmanager: PathBuf,
        source: SdkSource,
        folder: PathBuf,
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

/// One command: what runs, and the line the listing shows.
struct Step {
    invocation: Invocation,
    shown: String,
}

/// Offers, asks for and runs the commands that install what `report`'s rows found missing,
/// then runs every check again. With nothing to install it says so and ends as `doctor` does.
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
        // No answer: the next line starts after the question.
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

/// The lines under the listing, or under "nothing doctor --fix can install": which SDK's
/// `sdkmanager` the listing runs, named by its setting and never by its path, and, when the
/// licence row holds the missing SDK packages back, what to do first.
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

/// `y` or `Y` alone; `read_answer` has dropped the line ending, `\r` included.
fn is_yes(answer: &str) -> bool {
    matches!(answer, "y" | "Y")
}

/// The commands for every row with an [`Install`], in the order of the three kinds, whatever the
/// order of the rows (the Apple rows come after the Android ones): the toolchain and the
/// targets of every row as one `rustup target add`, then cargo-ndk, then the SDK packages, so a
/// failed `sdkmanager` never holds back a Rust target. An `sdkmanager.bat` whose path a batch
/// file cannot take is refused here, before anything is listed (exit 2).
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

/// The report's installs, a stable sort on their kind (rustup, cargo-ndk, `sdkmanager`), with
/// the `Targets` of every row joined into the first: all of them run `rustup` in one folder.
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
        Install::Toolchain {
            rustup,
            folder,
            targets,
        } => toolchain_install(system, rustup, folder, targets),
        Install::Targets {
            rustup,
            folder,
            missing,
        } => vec![target_add(system, rustup, folder, missing)],
        Install::CargoNdk {
            cargo,
            folder,
            pinned,
        } => vec![cargo_ndk_install(system, cargo, folder, *pinned)],
        Install::Packages {
            sdkmanager,
            folder,
            names,
            ..
        } => vec![package_install(system, sdkmanager, folder, names)?],
    };
    Ok(invocations)
}

/// A Rust tool's command with the probes' environment (`rust_probe`): its `RUSTUP_AUTO_INSTALL=0`
/// keeps `cargo install` from downloading a toolchain the listing does not show.
fn rust_command(
    system: &dyn System,
    program: &Path,
    folder: &Path,
    arguments: &[&str],
) -> Invocation {
    rust_probe(system, program, folder).args(arguments.iter().copied())
}

fn cargo_ndk_install(system: &dyn System, cargo: &Path, folder: &Path, pinned: bool) -> Invocation {
    let invocation = rust_command(
        system,
        cargo,
        folder,
        &[
            "install",
            "cargo-ndk",
            "--version",
            CARGO_NDK_VERSION,
            "--locked",
        ],
    );
    if pinned {
        invocation.set("RUSTUP_TOOLCHAIN", RUST_VERSION)
    } else {
        invocation
    }
}

/// The pinned toolchain, then `targets` (those of the app's platforms) when there are any.
fn toolchain_install(
    system: &dyn System,
    rustup: &Path,
    folder: &Path,
    targets: &[&str],
) -> Vec<Invocation> {
    let mut commands = vec![rust_command(
        system,
        rustup,
        folder,
        &["toolchain", "install", RUST_VERSION],
    )];
    if !targets.is_empty() {
        commands.push(target_add(system, rustup, folder, targets));
    }
    commands
}

fn target_add(system: &dyn System, rustup: &Path, folder: &Path, targets: &[&str]) -> Invocation {
    rust_command(
        system,
        rustup,
        folder,
        &["target", "add", "--toolchain", RUST_VERSION],
    )
    .args(targets.iter().copied())
}

/// `sdkmanager <names>`. On Windows it is `sdkmanager.bat`, so its path, which comes from the
/// machine, and every name pass the batch-file check before anything is listed (exit 2). The
/// names are the pins' (`platforms;android-36`), whose `;` the check allows; the port checks the
/// run again.
pub(super) fn package_install(
    system: &dyn System,
    sdkmanager: &Path,
    folder: &Path,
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
    Ok(Invocation::new(sdkmanager, folder).args(names))
}

/// The listing's form of `invocation`: the program's file name and its arguments, an argument
/// that holds a `;` or a blank in double quotes, as the fix lines print `sdkmanager`'s names. No
/// folder of this machine is shown; `-v` prints each whole command line before it runs.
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

/// Streams one command; a failure, or a command that cannot start, stops the rest (exit 1),
/// the tool's own error being on the terminal.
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
