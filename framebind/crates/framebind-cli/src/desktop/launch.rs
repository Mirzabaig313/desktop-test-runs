//! `run linux` and `run windows`: builds the app and starts it with its log on the terminal.
//!
//! On Linux the app ends with the tool, even when only the tool is killed ([`System::supervise`]).
//! On Windows that would take a job object, whose calls need `unsafe`, so an app can outlive a tool
//! that is killed. Ctrl-C ends a debug program there, but not a release program, which has no
//! console.
//!
//! With `--check` the app ends by itself once it has drawn a frame and come to rest. The rules for
//! its lines are those of `read_check_verdict` in `scripts/build-desktop.sh`.

use super::route::{Built, Purpose, Request};
use crate::arguments::{Platform, RunOptions};
use crate::exit::Failure;
use crate::output::Console;
use crate::system::{Invocation, MAX_CHECK_RUN_MS, Status, System, announce};

/// Keeps a count within a `u64`.
const MAX_COUNT_DIGITS: usize = 18;

pub(super) fn run(
    options: &RunOptions,
    verbose: bool,
    system: &dyn System,
    console: &dyn Console,
) -> Result<(), Failure> {
    let build_options = options.build_options();
    let request = Request {
        options: &build_options,
        purpose: Purpose::Run,
        verbose,
        system,
        console,
    };
    let Built { program, folder } = super::build(&request)?;
    let app = Invocation::new(program, folder).without_input();
    if options.check {
        return check(&request, app.arg("--check"));
    }
    let is_windows = options.platform == Platform::Windows;
    request.say(if is_windows && request.is_release() {
        "Starting the app; its log follows. Close its window to end it: Ctrl-C ends framebind alone, \
         since a release program has no console."
    } else {
        "Starting the app; its log follows, and Ctrl-C ends it."
    })?;
    announce(&app, verbose);
    let ran = if is_windows {
        system.run_lines_within(&app, None, &mut |line| request.warn(line))
    } else {
        system.supervise(&app)
    };
    ended(options.platform, ran.map_err(|_| cannot_start())?)
}

fn cannot_start() -> Failure {
    Failure::step_failed("the app cannot be started")
}

/// Turns the app's exit status into a result. The codes are those of `framebind_linux::run` and
/// `framebind_windows::run`.
pub(super) fn ended(platform: Platform, status: Status) -> Result<(), Failure> {
    let sentence = match status.code {
        Some(0) => return Ok(()),
        Some(2) => "the app refused to start; its line above says why".to_owned(),
        Some(3) if platform == Platform::Windows => {
            "neither Direct3D 11 nor Vulkan started; framebind doctor checks both".to_owned()
        }
        Some(3) => "no Vulkan device draws here; framebind doctor checks the driver".to_owned(),
        Some(4) if platform == Platform::Windows => {
            "the app's window or its event loop failed; its line above says why".to_owned()
        }
        Some(4) => "no Wayland display; X11 sessions do not run 0.1.0 apps".to_owned(),
        Some(101) => "the app panicked".to_owned(),
        // Windows' own error codes, such as the one for a missing DLL, are negative here. They are
        // documented in hexadecimal.
        Some(code) if code < 0 => {
            format!(
                "the app ended with Windows' error {:#010X}",
                code.cast_unsigned()
            )
        }
        Some(code) => format!("the app ended with exit code {code}"),
        None => "the app was ended by a signal".to_owned(),
    };
    Err(Failure::step_failed(sentence))
}

/// Runs the app with `--check` and passes its lines on.
fn check(request: &Request<'_>, app: Invocation) -> Result<(), Failure> {
    announce(&app, request.verbose);
    let mut verdict = Verdict::default();
    let ran = request
        .system
        .run_lines_within(&app, Some(MAX_CHECK_RUN_MS), &mut |line| {
            request.warn(line);
            verdict.read(line);
        });
    if let Some(Err(reason)) = verdict.outcome {
        return Err(Failure::step_failed(format!("the check failed: {reason}")));
    }
    match ran {
        Ok(status) => ended(request.options.platform, status)?,
        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => {
            return Err(Failure::step_failed(format!(
                "the check failed: the app did not end within {} s",
                MAX_CHECK_RUN_MS / 1_000
            )));
        }
        Err(_) => return Err(cannot_start()),
    }
    if verdict.outcome.is_none() {
        return Err(Failure::step_failed(
            "the check failed: the app ended before it came to rest",
        ));
    }
    request.say("ok check")
}

/// What the lines of a check run say so far.
#[derive(Debug, Default)]
pub(super) struct Verdict {
    /// Frames presented since the start.
    presented: u64,
    /// Set by the first line that decides.
    pub(super) outcome: Option<Result<(), &'static str>>,
}

impl Verdict {
    /// Reads `presented=<n>` and `rest_frames=<n> rest_cpu_ticks=<n>`. The second one decides. A
    /// malformed line fails the check, so a missing count never reads as zero.
    pub(super) fn read(&mut self, line: &str) {
        if self.outcome.is_some() {
            return;
        }
        if let Some(text) = line.strip_prefix("presented=") {
            match count(text) {
                Some(presented) => self.presented = presented,
                None => self.outcome = Some(Err("a presented line is malformed")),
            }
        } else if line.starts_with("rest_") {
            self.outcome = Some(self.at_rest(line));
        }
    }

    fn at_rest(&self, line: &str) -> Result<(), &'static str> {
        let counts = line
            .strip_prefix("rest_frames=")
            .and_then(|rest| rest.split_once(" rest_cpu_ticks="))
            .and_then(|(frames, ticks)| Some((count(frames)?, count(ticks)?)));
        match counts {
            None => Err("the line about rest is malformed"),
            Some(_) if self.presented == 0 => Err("no frame was presented"),
            Some((frames, _)) if frames != 0 => Err("the app drew at rest"),
            // The clock charges a whole tick to whatever runs when it fires, so one tick can be
            // chance.
            Some((_, 1)) => Err(
                "the app used the processor at rest, for one tick of the system's clock; on a busy \
                 machine that can be chance, so run the check once more",
            ),
            Some((_, ticks)) if ticks != 0 => Err("the app used the processor at rest"),
            Some(_) => Ok(()),
        }
    }
}

/// At most [`MAX_COUNT_DIGITS`] digits and nothing else.
fn count(text: &str) -> Option<u64> {
    let is_count = (1..=MAX_COUNT_DIGITS).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_digit());
    is_count.then(|| text.parse().ok()).flatten()
}
