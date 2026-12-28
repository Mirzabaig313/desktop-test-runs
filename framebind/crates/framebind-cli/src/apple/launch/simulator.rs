//! `run ios-sim`: installs the app in the booted simulator, starts it and follows its log.
//!
//! Every call names the simulator by its UDID, so all of them reach the same one. The shell logs
//! through `os_log`, which `simctl launch --console` does not show, so `log stream` runs inside the
//! simulator. It does not end with the app, and the app keeps running after Ctrl-C.

use std::path::Path;

use super::{HOST_SUBSYSTEM, Run, log_stream_arguments};
use crate::exit::Failure;
use crate::system::Invocation;

/// The lengths of a UDID's groups of hexadecimal digits.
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

/// Runs `simctl` on the terminal. `word` names the subcommand in the message.
fn succeeded(run: &Run<'_>, invocation: &Invocation, word: &str) -> Result<(), Failure> {
    if run.stream(invocation, "xcrun")?.succeeded() {
        return Ok(());
    }
    Err(Failure::step_failed(format!(
        "xcrun simctl {word} failed; its message is above"
    )))
}

/// The UDID of `--device`, in capital letters as `simctl` prints it.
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

/// The requested simulator if it is booted, else the only booted one.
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

/// The booted simulators in the output of `simctl list devices`: lines that end in `(<UDID>)
/// (Booted)`, below a header `-- iOS <version> --`. Those of other systems are skipped.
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
