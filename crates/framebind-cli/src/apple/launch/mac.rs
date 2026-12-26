//! `run mac`: the app's executable and `log stream` side by side until the app ends or Ctrl-C.
//!
//! The log starts first so the app's first lines are in it. The executable is started directly,
//! not through `open`, so the tool has its process and its exit code, and the app's own standard
//! output and error reach the terminal. The predicate holds the shell's subsystem and the app's
//! process name (the checked `CFBundleExecutable`), so another Framebind app that runs at the
//! same time adds no lines.

use super::{HOST_SUBSYSTEM, Run, log_stream_arguments};
use crate::exit::Failure;
use crate::system::{FirstEnd, Followed, Invocation, Status};

pub(super) fn run(run: &Run<'_>) -> Result<(), Failure> {
    let log = run.tool("log")?;
    let built = run.build()?;
    let name = &built.app.executable;
    let folder = &built.app.folder;
    let log_call = Invocation::new(log, folder).args(log_stream_arguments(name));
    let app_call = Invocation::new(&built.made.executable, folder);
    run.say(&format!(
        "Starting {name} and following its log (subsystem {HOST_SUBSYSTEM}); Ctrl-C ends both."
    ))?;
    run.announce(&log_call);
    run.announce(&app_call);
    let followed = run
        .system
        .follow(&app_call, &log_call)
        .map_err(|_| Failure::step_failed("the app or log stream could not be started"))?;
    ended(followed)
}

/// The run's result from how the two tools ended. The app ending with 0 is the run done; the app
/// failing, or the log ending first (which stopped the app), is exit 1.
fn ended(followed: Followed) -> Result<(), Failure> {
    match followed.first {
        FirstEnd::App if followed.app.succeeded() => Ok(()),
        FirstEnd::App => Err(Failure::step_failed(match followed.app.code {
            Some(code) => format!("the app ended with exit code {code}"),
            None => "the app was ended by a signal".to_owned(),
        })),
        FirstEnd::Log => Err(Failure::step_failed(format!(
            "log stream {} before the app did, and the app was stopped",
            how(followed.log)
        ))),
    }
}

fn how(status: Status) -> String {
    match status.code {
        Some(code) => format!("ended with exit code {code}"),
        None => "was ended by a signal".to_owned(),
    }
}
