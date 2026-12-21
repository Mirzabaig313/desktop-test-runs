//! `framebind run`: builds the app for the chosen device, installs it, starts it and follows its
//! log, through `adb`. It never taps, swipes or changes a setting of the device.
//!
//! The device is `--device`, else `ANDROID_SERIAL`, else the one device `adb devices` lists as
//! ready ([`device::pick`]); every later `adb` call names it with `-s`. `adb shell` hands its
//! words to the device's shell, so nothing the device printed is passed on unchecked: the launcher
//! component comes from [`launcher_component`], which accepts only the app's own package and a
//! class name of letters, digits and `_` (no `$`, no blank, no `;`), and the process id is one
//! number the tool parsed and prints back from the number. The output forms of `cmd package
//! resolve-activity`, `am start`, `pidof` and `ps -A -o PID,NAME` are not checked against a
//! device on every API level, so each reader refuses what it does not recognise, with a fixed
//! sentence that quotes nothing. A host `adb` too old for shell protocol v2 (API 24 and later
//! devices have it, current platform-tools speak it) exits 0 for every `adb shell` call, which
//! the pid reader then calls unreadable.
//!
//! The log ends on Ctrl-C only: `adb logcat --pid` does not end when the app's process does, so
//! after the app exits or crashes the run waits and shows nothing more. The backlog of the tag
//! is read from the start of the buffer (no `-T`, which would drop the app's first lines), so a
//! line of an earlier process that once had the same pid can show first.

#[cfg(test)]
mod tests;

use std::path::Path;
use std::time::Duration;

use crate::apk;
use crate::arguments::{Abi, BuildOptions, RunOptions};
use crate::device::{self, Refusal};
use crate::exit::Failure;
use crate::output;
use crate::system::{Captured, Invocation, System, announce};
use crate::tools;

/// The most tries to find the app's process after `am start`, which can return before the
/// process exists. After the last try the run ends with exit 1 and a fixed sentence.
const PID_ATTEMPTS: usize = 20;

/// The wait between two tries: none before the first, so the tries span about 5 seconds with the
/// adb round trips.
const PID_PAUSE: Duration = Duration::from_millis(250);

/// The most characters of a launcher's class name the tool passes to `am start`.
const MAX_CLASS_CHARS: usize = 200;

/// The line printed before `adb install`, which a phone may hold until its owner confirms.
const INSTALL_NOTICE: &str = "Confirm the install on the phone if it asks.\n";

/// The line printed before the log starts.
const FOLLOWING_NOTICE: &str = "Following the log of the app (tag Framebind); Ctrl-C ends it.\n";

/// The log tag the framework uses.
const LOG_TAG: &str = "Framebind";

/// The category `resolve-activity` looks for.
const LAUNCHER_CATEGORY: &str = "android.intent.category.LAUNCHER";

/// Builds, installs, starts and follows the app on one device.
pub(crate) fn run(options: &RunOptions, verbose: bool, system: &dyn System) -> Result<(), Failure> {
    launch(options, verbose, system, &mut output::write_out)
}

/// [`run`] with the writer of its own lines given, so a test sees when each line is said.
fn launch(
    options: &RunOptions,
    verbose: bool,
    system: &dyn System,
    say: &mut dyn FnMut(&str) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let named = requested_serial(options, system)?;
    let prepared = apk::prepare(system, &[])?;
    let adb = tools::adb(system, Some(&prepared.sdk.folder)).ok_or_else(|| {
        Failure::setup(
            "adb is not in the SDK's platform-tools or on PATH; framebind doctor shows how to \
             install it",
        )
    })?;
    let folder = prepared.app.folder.as_path();
    let serial = choose_device(system, verbose, &adb, folder, named.as_deref())?;
    let abi = apk::abi_of_device(system, verbose, &adb, folder, &serial)?;
    let build = BuildOptions {
        profile: options.profile,
        // `assemble` takes the ABIs from its last argument, the chosen device's, not from here.
        abi: Abi::Device,
        allow_screenshots: false,
        gradle_arguments: Vec::new(),
        ..BuildOptions::default()
    };
    let apk = apk::assemble(system, verbose, &prepared, &build, &[abi])?;
    let target = Target {
        system,
        verbose,
        adb: &adb,
        folder,
        serial: &serial,
    };
    say(INSTALL_NOTICE)?;
    target.install(&apk)?;
    let id = prepared.app.android_id.as_str();
    let component = target.launcher(id)?;
    target.start(&component)?;
    let pid = target.process_id(id)?;
    say(FOLLOWING_NOTICE)?;
    target.follow(pid)
}

/// The serial the developer named: `--device` (a bad one is exit 64), else `ANDROID_SERIAL` (a
/// bad one is exit 2; an empty one is no choice, as adb reads it). Neither value is printed.
fn requested_serial(options: &RunOptions, system: &dyn System) -> Result<Option<String>, Failure> {
    if let Some(serial) = &options.device {
        return if device::is_serial(serial) {
            Ok(Some(serial.clone()))
        } else {
            Err(Failure::bad_arguments(
                "--device takes a serial of letters, digits, '.', '_', ':' and '-'",
            ))
        };
    }
    let Some(value) = system
        .var("ANDROID_SERIAL")
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    match value.to_str().filter(|text| device::is_serial(text)) {
        Some(serial) => Ok(Some(serial.to_owned())),
        None => Err(Failure::setup(
            "ANDROID_SERIAL is not a serial the tool passes to adb",
        )),
    }
}

/// Lists the devices and picks the one to use; each refusal is exit 2, a failed `adb devices`
/// is exit 1.
fn choose_device(
    system: &dyn System,
    verbose: bool,
    adb: &Path,
    folder: &Path,
    named: Option<&str>,
) -> Result<String, Failure> {
    let listed = device::list(system, verbose, adb, folder)
        .ok_or_else(|| Failure::step_failed("adb devices failed"))?;
    device::pick(&listed, named)
        .map(|one| one.serial.clone())
        .map_err(|refusal| Failure::setup(refusal_sentence(refusal)))
}

fn refusal_sentence(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::NoneReady => {
            "adb lists no ready device; connect a phone with USB debugging on, or start an \
             emulator"
        }
        Refusal::Unauthorized => {
            "the attached device is not authorized: allow USB debugging on the device"
        }
        Refusal::Several => {
            "adb lists more than one device; choose one with --device <serial> or ANDROID_SERIAL"
        }
        Refusal::NotAttached => {
            "the device named by --device or ANDROID_SERIAL is not attached; adb devices lists \
             the attached ones"
        }
        Refusal::NotReady => {
            "the device named by --device or ANDROID_SERIAL is not ready; adb devices shows its \
             state"
        }
        Refusal::OddSerial => "adb lists a device whose serial the tool does not pass on to adb",
    }
}

/// One device, reached with `adb -s <serial>` from the app's folder.
struct Target<'a> {
    system: &'a dyn System,
    verbose: bool,
    adb: &'a Path,
    folder: &'a Path,
    serial: &'a str,
}

impl Target<'_> {
    fn adb(&self) -> Invocation {
        Invocation::new(self.adb, self.folder).args(["-s", self.serial])
    }

    fn capture(&self, invocation: &Invocation) -> Result<Captured, Failure> {
        announce(invocation, self.verbose);
        self.system
            .run(invocation)
            .map_err(|_| Failure::step_failed("adb cannot be run"))
    }

    /// `adb install -r <apk>`, streamed: the phone's confirmation and adb's own message reach
    /// the terminal as they happen.
    fn install(&self, apk: &Path) -> Result<(), Failure> {
        let invocation = self.adb().args(["install", "-r"]).arg(apk);
        announce(&invocation, self.verbose);
        let status = self
            .system
            .stream(&invocation)
            .map_err(|_| Failure::step_failed("adb cannot be run"))?;
        if status.succeeded() {
            return Ok(());
        }
        Err(Failure::step_failed(
            "adb install failed; its message is above",
        ))
    }

    /// The app's launcher component, as `cmd package resolve-activity` names it.
    fn launcher(&self, id: &str) -> Result<String, Failure> {
        let invocation = self
            .adb()
            .args([
                "shell",
                "cmd",
                "package",
                "resolve-activity",
                "--brief",
                "-c",
            ])
            .args([LAUNCHER_CATEGORY, id]);
        let unexpected = || {
            Failure::step_failed("adb gave no single launcher activity in the form package/class")
        };
        let captured = self.capture(&invocation)?;
        if !captured.status.succeeded() {
            return Err(unexpected());
        }
        launcher_component(&captured.output_lines(), id).ok_or_else(unexpected)
    }

    /// `am start -n <component>`; `component` is [`launcher_component`]'s, the one text from
    /// the device that reaches a shell command line.
    fn start(&self, component: &str) -> Result<(), Failure> {
        let invocation = self.adb().args(["shell", "am", "start", "-n", component]);
        let captured = self.capture(&invocation)?;
        if start_failed(&captured) {
            return Err(Failure::step_failed("the device did not start the app"));
        }
        Ok(())
    }

    /// The app's process id: `pidof`, and `ps -A -o PID,NAME` where `pidof` does not exist,
    /// tried up to [`PID_ATTEMPTS`] times, [`PID_PAUSE`] apart, while the process is not there
    /// yet or an earlier one of the app is still stopping.
    fn process_id(&self, id: &str) -> Result<u32, Failure> {
        let mut use_ps = false;
        let mut last = PidAnswer::NotRunning;
        for attempt in 0..PID_ATTEMPTS {
            if attempt > 0 {
                self.system.pause(PID_PAUSE);
            }
            let mut answer = if use_ps {
                self.process_list(id)?
            } else {
                self.pidof(id)?
            };
            if answer == PidAnswer::Unavailable {
                use_ps = true;
                answer = self.process_list(id)?;
            }
            match answer {
                PidAnswer::Found(pid) => return Ok(pid),
                PidAnswer::NotRunning | PidAnswer::Several => last = answer,
                PidAnswer::Unavailable | PidAnswer::Unreadable => {
                    return Err(Failure::step_failed(
                        "the device's process list is not in a form the tool reads",
                    ));
                }
            }
        }
        Err(Failure::step_failed(if last == PidAnswer::Several {
            "more than one process of the app runs (another user, or one still stopping); stop \
             the others and run it again"
        } else {
            "the app's process did not appear within 5 seconds of the start; if the app stopped \
             at launch, adb logcat -b crash shows why"
        }))
    }

    fn pidof(&self, id: &str) -> Result<PidAnswer, Failure> {
        let invocation = self.adb().args(["shell", "pidof", id]);
        Ok(read_pidof(&self.capture(&invocation)?))
    }

    fn process_list(&self, id: &str) -> Result<PidAnswer, Failure> {
        let invocation = self.adb().args(["shell", "ps", "-A", "-o", "PID,NAME"]);
        Ok(read_process_list(&self.capture(&invocation)?, id))
    }

    /// `adb logcat --pid=<pid> -s Framebind`, streamed until Ctrl-C: logcat does not end when
    /// the app's process does. The log is read, never cleared.
    fn follow(&self, pid: u32) -> Result<(), Failure> {
        let invocation = self
            .adb()
            .args(["logcat", &format!("--pid={pid}"), "-s", LOG_TAG]);
        announce(&invocation, self.verbose);
        let status = self
            .system
            .stream(&invocation)
            .map_err(|_| Failure::step_failed("adb cannot be run"))?;
        if status.succeeded() {
            return Ok(());
        }
        Err(Failure::step_failed("adb logcat ended with an error"))
    }
}

/// What the device said about the app's process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PidAnswer {
    Found(u32),
    /// The command ran and the app has no process (yet).
    NotRunning,
    /// The command does not exist or could not run on the device.
    Unavailable,
    /// More than one process has the app's name (another user, a work profile, or one still
    /// stopping): tried again within the bound.
    Several,
    /// The answer is not in the form the tool reads.
    Unreadable,
}

/// A process id of 1 to 10 ASCII digits that is more than 0 and fits `u32`.
fn parse_pid(text: &str) -> Option<u32> {
    if text.is_empty() || text.len() > 10 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|pid| *pid > 0)
}

fn has_text(lines: &[String]) -> bool {
    lines.iter().any(|line| !line.trim().is_empty())
}

/// `pidof <id>`: exit 0 with one process id, or with several (all of them process ids); exit 1
/// with no text is "not running"; any other exit (127 where `pidof` is missing) or text on
/// standard error is unavailable.
fn read_pidof(captured: &Captured) -> PidAnswer {
    let output = captured.output_lines();
    match captured.status.code {
        Some(0) => {
            let words: Vec<&str> = output
                .iter()
                .flat_map(|line| line.split_whitespace())
                .collect();
            let pids: Option<Vec<u32>> = words.iter().map(|word| parse_pid(word)).collect();
            match pids.as_deref() {
                Some([one]) => PidAnswer::Found(*one),
                Some([_, _, ..]) => PidAnswer::Several,
                _ => PidAnswer::Unreadable,
            }
        }
        Some(1) if !has_text(&output) && !has_text(&captured.error_lines()) => {
            PidAnswer::NotRunning
        }
        _ => PidAnswer::Unavailable,
    }
}

/// `ps -A -o PID,NAME`: a header line whose words are `PID` and one more, then one
/// `<pid> <name>` line per process; the app is the line whose name is exactly `id`. Any other
/// line is unreadable, and more than one match is [`PidAnswer::Several`].
fn read_process_list(captured: &Captured, id: &str) -> PidAnswer {
    if !captured.status.succeeded() {
        return PidAnswer::Unreadable;
    }
    let lines = captured.output_lines();
    let mut rows = lines.iter().filter(|line| !line.trim().is_empty());
    let header_ok = rows.next().is_some_and(|header| {
        matches!(
            header.split_whitespace().collect::<Vec<_>>()[..],
            ["PID", _]
        )
    });
    if !header_ok {
        return PidAnswer::Unreadable;
    }
    let mut found = None;
    let mut several = false;
    for row in rows {
        let Some((pid, name)) = row.trim().split_once(char::is_whitespace) else {
            return PidAnswer::Unreadable;
        };
        let Some(pid) = parse_pid(pid) else {
            return PidAnswer::Unreadable;
        };
        if name.trim() == id {
            several |= found.replace(pid).is_some();
        }
    }
    match found {
        Some(_) if several => PidAnswer::Several,
        Some(pid) => PidAnswer::Found(pid),
        None => PidAnswer::NotRunning,
    }
}

/// Whether `am start` failed: a non-zero exit, or a line that starts with `Error`, which older
/// Android versions print with exit 0.
fn start_failed(captured: &Captured) -> bool {
    !captured.status.succeeded()
        || captured
            .output_lines()
            .iter()
            .chain(captured.error_lines().iter())
            .any(|line| line.trim_start().starts_with("Error"))
}

/// The launcher component in the lines of `resolve-activity --brief`: exactly one line holds a
/// `/`, it is the last non-blank line (the one before it, `priority=...`, holds none), and it
/// is `<id>/<class>` with the app's own id and a class of 1 to [`MAX_CLASS_CHARS`] characters:
/// optionally a leading `.`, then names of ASCII letters, digits and `_` (not starting with a
/// digit) joined by single dots. The text is trimmed of blanks at its ends and holds no `$`,
/// quote, blank or shell character, so the device's shell reads it as one word.
fn launcher_component(lines: &[String], id: &str) -> Option<String> {
    let rows: Vec<&str> = lines
        .iter()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .collect();
    let mut with_slash = rows.iter().filter(|line| line.contains('/'));
    let component = *with_slash.next()?;
    if with_slash.next().is_some() || rows.last() != Some(&component) {
        return None;
    }
    let (package, class) = component.split_once('/')?;
    (package == id && is_class_name(class)).then(|| component.to_owned())
}

fn is_class_name(class: &str) -> bool {
    let names = class.strip_prefix('.').unwrap_or(class);
    class.len() <= MAX_CLASS_CHARS
        && names.split('.').all(|name| {
            let mut characters = name.chars();
            characters
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
                && characters.all(|rest| rest.is_ascii_alphanumeric() || rest == '_')
        })
}
