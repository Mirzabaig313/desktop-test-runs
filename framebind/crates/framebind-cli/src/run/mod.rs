//! `framebind run` on an Android device: builds the app, installs it, starts it and follows its
//! log.
//!
//! `adb shell` passes its words to the device's shell. Of what the device prints, only a checked
//! component name ([`launcher_component`]) and a parsed process id go back to it. A form of output
//! that is not recognised is refused.
//!
//! The log ends with Ctrl-C only, since `adb logcat --pid` does not end when the app's process
//! does. It is read from the start of the buffer, so it can begin with lines of an older process
//! that had the same id.

#[cfg(test)]
mod tests;

use std::path::Path;
use std::time::Duration;

use crate::apk;
use crate::arguments::{Abi, BuildOptions, RunOptions};
use crate::device::{self, Refusal};
use crate::exit::Failure;
use crate::output;
use crate::project::is_class_name;
use crate::system::{Captured, Invocation, System, announce};
use crate::tools;

/// `am start` can return before the process exists. With [`PID_PAUSE`] the tries take about 5
/// seconds.
const PID_ATTEMPTS: usize = 20;

const PID_PAUSE: Duration = Duration::from_millis(250);

/// The longest class name passed to `am start`.
const MAX_CLASS_CHARS: usize = 200;

/// `adb install` can wait for a confirmation on the phone.
const INSTALL_NOTICE: &str = "Confirm the install on the phone if it asks.\n";

const FOLLOWING_NOTICE: &str = "Following the log of the app (tag Framebind); Ctrl-C ends it.\n";

const LOG_TAG: &str = "Framebind";

const LAUNCHER_CATEGORY: &str = "android.intent.category.LAUNCHER";

pub(crate) fn run(options: &RunOptions, verbose: bool, system: &dyn System) -> Result<(), Failure> {
    launch(options, verbose, system, &mut output::write_out)
}

/// [`run`] with the writer of its own lines, for tests.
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
        // Not used: `assemble` takes the ABIs from its last argument.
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

/// `--device`, else `ANDROID_SERIAL`. An empty variable is no choice, as in adb. A bad value is
/// refused and not printed.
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

/// The serial of the device to use.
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

/// One device, reached with `adb -s <serial>`.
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

    /// Runs on the terminal, for adb's own messages and the wait for a confirmation.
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

    /// The app's launcher activity, as `<package>/<class>`.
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

    /// `component` comes from [`launcher_component`], so it is safe in a shell command.
    fn start(&self, component: &str) -> Result<(), Failure> {
        let invocation = self.adb().args(["shell", "am", "start", "-n", component]);
        let captured = self.capture(&invocation)?;
        if start_failed(&captured) {
            return Err(Failure::step_failed("the device did not start the app"));
        }
        Ok(())
    }

    /// Waits for the app's process. Uses `ps` on a device without `pidof`.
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

    /// Runs until Ctrl-C.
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

/// What the device says about the app's process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PidAnswer {
    Found(u32),
    /// The app has no process, or not yet.
    NotRunning,
    /// The command does not exist on the device.
    Unavailable,
    /// More than one process has the app's name: another user's, or one that is still stopping.
    Several,
    /// The answer has another form.
    Unreadable,
}

fn parse_pid(text: &str) -> Option<u32> {
    if text.is_empty() || text.len() > 10 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|pid| *pid > 0)
}

fn has_text(lines: &[String]) -> bool {
    lines.iter().any(|line| !line.trim().is_empty())
}

/// `pidof` exits with 1 and prints nothing when there is no such process.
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

/// Reads the output of `ps -A -o PID,NAME`: a header, then one `<pid> <name>` per line.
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

/// Older Android versions print `Error` and exit with 0.
fn start_failed(captured: &Captured) -> bool {
    !captured.status.succeeded()
        || captured
            .output_lines()
            .iter()
            .chain(captured.error_lines().iter())
            .any(|line| line.trim_start().starts_with("Error"))
}

/// The component in the output of `resolve-activity --brief`.
///
/// It is the last line and the only one with a `/`. The package must be the app's, and the class
/// may hold only letters, digits, `_` and dots, so the device's shell reads it as one word.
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
    let name = class.strip_prefix('.').unwrap_or(class);
    let is_safe = class.len() <= MAX_CLASS_CHARS && is_class_name(name);
    (package == id && is_safe).then(|| component.to_owned())
}
