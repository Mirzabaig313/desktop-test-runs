//! `run ios-sim`: install the built `.app` in the one booted simulator, launch it and follow its
//! log until Ctrl-C.
//!
//! Nothing is booted, shut down or installed: a run with no booted simulator is refused before
//! the build starts. The simulator is named by its UDID in every call, from `--device` or from
//! the one booted simulator, so the install, the launch and the log cannot reach different
//! ones. The shell logs through `os_log` and writes to standard error only under `--check`, so
//! `simctl launch --console` would show nothing of it: the log is `log stream` run inside the
//! simulator with `simctl spawn`, which is where its processes log. The log ends on Ctrl-C only,
//! as Android's: `log stream` does not end when the app does. The app keeps running after it. The
//! log call runs under the guard of `System::supervise`, so a signal to the tool alone ends it
//! too.
//!
//! The form of `simctl list devices booted` is read from a Mac with no runtime and from
//! Apple's documented layout: a `-- iOS <version> --` header, then a line for each device that
//! holds its name, its UDID in parentheses and `(Booted)`. A line in another form, or under
//! another system's header, is not a booted simulator to the tool.

use std::path::Path;

use super::{HOST_SUBSYSTEM, Run, log_stream_arguments};
use crate::exit::Failure;
use crate::system::Invocation;

/// A UDID is 8-4-4-4-12 hexadecimal digits.
const UDID_GROUPS: [usize; 5] = [8, 4, 4, 4, 12];

pub(super) fn run(run: &Run<'_>) -> Result<(), Failure> {
    let requested = requested_udid(run)?;
    let xcrun = run.tool("xcrun")?;
    let udid = choose(run, &xcrun, requested)?;
    let built = run.build()?;
    let folder = built.app.folder.as_path();
    let simctl = || {
        Invocation::new(&xcrun, folder)
            .without_input()
            .arg("simctl")
    };
    let install = simctl().args(["install", &udid]).arg(&built.made.bundle);
    succeeded(run, &install, "install")?;
    run.say("ok install")?;
    let launch = simctl()
        .args(["launch", "--terminate-running-process", &udid])
        .arg(&built.app.settings.id);
    succeeded(run, &launch, "launch")?;
    run.say("ok launch")?;
    let log = simctl()
        .args(["spawn", &udid, "log"])
        .args(log_stream_arguments(&built.app.executable));
    run.say(&format!(
        "Following the log of the app (subsystem {HOST_SUBSYSTEM}); Ctrl-C ends it."
    ))?;
    if run.supervise(&log, "xcrun")?.succeeded() {
        return Ok(());
    }
    Err(Failure::step_failed(
        "the log of the simulator ended with an error",
    ))
}

/// Runs a `simctl` call that must succeed, its own messages on the terminal.
fn succeeded(run: &Run<'_>, invocation: &Invocation, word: &str) -> Result<(), Failure> {
    if run.stream(invocation, "xcrun")?.succeeded() {
        return Ok(());
    }
    Err(Failure::step_failed(format!(
        "xcrun simctl {word} failed; its message is above"
    )))
}

/// The UDID `--device` names, upper-cased as `simctl` prints it; a value that is no UDID is a
/// bad argument, and nothing it held is printed.
fn requested_udid(run: &Run<'_>) -> Result<Option<String>, Failure> {
    let Some(device) = &run.options.device else {
        return Ok(None);
    };
    if !is_udid(device) {
        return Err(Failure::bad_arguments(
            "--device takes a simulator's UDID for ios-sim (xcrun simctl list devices booted \
             shows it)",
        ));
    }
    Ok(Some(device.to_ascii_uppercase()))
}

/// The simulator to use: the requested one if it is booted, else the one booted simulator.
fn choose(run: &Run<'_>, xcrun: &Path, requested: Option<String>) -> Result<String, Failure> {
    let folder = run
        .system
        .current_dir()
        .map_err(|_| Failure::setup("the current folder cannot be read"))?;
    let list = Invocation::new(xcrun, folder).args(["simctl", "list", "devices", "booted"]);
    run.announce(&list);
    let captured = run
        .system
        .run(&list)
        .map_err(|_| Failure::step_failed("xcrun cannot be run"))?;
    if !captured.status.succeeded() {
        return Err(Failure::step_failed("xcrun simctl list failed"));
    }
    let mut booted = booted_simulators(&captured.output_lines());
    match requested {
        Some(udid) if booted.contains(&udid) => Ok(udid),
        Some(_) => Err(Failure::setup(
            "the simulator --device names is not booted; xcrun simctl list devices booted shows \
             the booted ones",
        )),
        None if booted.len() == 1 => Ok(booted.remove(0)),
        None if booted.is_empty() => Err(Failure::setup(
            "no iOS Simulator is booted; boot one (open -a Simulator, or xcrun simctl boot \
             <name>) and run this again",
        )),
        None => Err(Failure::setup(
            "more than one iOS Simulator is booted; choose one with --device <udid> (xcrun \
             simctl list devices booted shows them)",
        )),
    }
}

/// The UDIDs of the lines of `simctl list devices` that end in `(<UDID>) (Booted)` under a
/// `-- iOS <version> --` header, upper-cased. The sections of the other systems (watchOS, tvOS,
/// visionOS, the unavailable runtimes) are no target of an iPhone app, and a line before any
/// header is none.
pub(in crate::apple) fn booted_simulators(lines: &[String]) -> Vec<String> {
    let mut in_ios = false;
    let mut found = Vec::new();
    for line in lines {
        let text = line.trim();
        if text.starts_with("== ") || (text.starts_with("-- ") && text.ends_with(" --")) {
            in_ios = text.starts_with("-- iOS ");
        } else if in_ios {
            found.extend(booted_udid(line));
        }
    }
    found
}

fn booted_udid(line: &str) -> Option<String> {
    let rest = line.trim_end().strip_suffix("(Booted)")?.trim_end();
    let (_, udid) = rest.strip_suffix(')')?.rsplit_once('(')?;
    is_udid(udid).then(|| udid.to_ascii_uppercase())
}

fn is_udid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == UDID_GROUPS.len()
        && groups.iter().zip(UDID_GROUPS).all(|(group, length)| {
            group.len() == length && group.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}
