//! `run mac`: runs the app and `log stream` side by side until the app ends.
//!
//! The executable is started directly and not with `open`, which gives its exit code and its
//! output. The log is limited to the app's process, so other Framebind apps do not show up in it.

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

/// The log ending first is an error, since it stopped the app.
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
