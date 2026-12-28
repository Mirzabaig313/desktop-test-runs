//! [`super::System::follow`] and [`super::System::supervise`] on the real machine.
//!
//! Each tool leads a process group of its own. A thread waits for each, and the first that ends
//! makes the `guard` stop the other. The guard also stops them when `framebind` itself ends. A tool
//! that ignores SIGTERM keeps the run waiting. On Windows both calls are `Unsupported`.

#[cfg(unix)]
mod guard;
#[cfg(unix)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only tests parse an id or signal a single process"
    )
)]
pub(super) mod process_id;
#[cfg(all(test, unix))]
mod tests;

use std::io;

use super::{Followed, Invocation, Status};

#[cfg(unix)]
pub(super) fn follow(app: &Invocation, log: &Invocation) -> io::Result<Followed> {
    follow_with(app, log, &unix::start)
}

/// [`follow`] with its way to start a tool, which a test can make fail.
#[cfg(unix)]
fn follow_with(
    app: &Invocation,
    log: &Invocation,
    start: &dyn Fn(&Invocation) -> io::Result<std::process::Child>,
) -> io::Result<Followed> {
    use super::real::stop;
    use super::refuse_unsafe_batch;

    refuse_unsafe_batch(app)?;
    refuse_unsafe_batch(log)?;
    let mut log_child = start(log)?;
    let mut app_child = match start(app) {
        Ok(child) => child,
        Err(error) => {
            stop(&mut log_child);
            return Err(error);
        }
    };
    let guard = match guard::Guard::arm(app_child.id(), log_child.id()) {
        Ok(guard) => guard,
        Err(error) => {
            stop(&mut app_child);
            stop(&mut log_child);
            return Err(error);
        }
    };
    unix::await_ends(app_child, log_child, guard)
}

#[cfg(unix)]
pub(super) fn supervise(tool: &Invocation) -> io::Result<Status> {
    use super::real::stop;
    use super::refuse_unsafe_batch;

    refuse_unsafe_batch(tool)?;
    let mut child = unix::start(tool)?;
    let guard = match guard::Guard::arm(child.id(), child.id()) {
        Ok(guard) => guard,
        Err(error) => {
            stop(&mut child);
            return Err(error);
        }
    };
    let waited = child.wait();
    guard.finish();
    Ok(Status {
        code: waited?.code(),
    })
}

#[cfg(not(unix))]
pub(super) fn follow(_app: &Invocation, _log: &Invocation) -> io::Result<Followed> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(not(unix))]
pub(super) fn supervise(_tool: &Invocation) -> io::Result<Status> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(unix)]
mod unix {
    use std::io;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Stdio};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::thread::Scope;

    use super::guard::{Guard, Stop};
    use crate::system::real::command;
    use crate::system::{FirstEnd, Followed, Invocation, Status};

    /// How a tool ended, from the thread that waited for it.
    type End = (FirstEnd, io::Result<Status>);

    /// Starts a tool without standard input, as the leader of a process group.
    pub(super) fn start(invocation: &Invocation) -> io::Result<Child> {
        command(invocation)
            .stdin(Stdio::null())
            .process_group(0)
            .spawn()
    }

    /// Waits for one tool to end, stops the other and waits for that too.
    pub(super) fn await_ends(app: Child, log: Child, mut guard: Guard) -> io::Result<Followed> {
        let (sender, receiver) = mpsc::channel();
        let ends = std::thread::scope(|scope| {
            wait_on(scope, FirstEnd::App, app, sender.clone());
            wait_on(scope, FirstEnd::Log, log, sender);
            let first = next_end(&receiver)?;
            let (ended, running) = match first.0 {
                FirstEnd::App => (Stop::App, Stop::Log),
                FirstEnd::Log => (Stop::Log, Stop::App),
            };
            drop(guard.forget(ended));
            // When this fails, the wait below lasts until the other tool ends by itself.
            drop(guard.send(running));
            let second = next_end(&receiver)?;
            Ok::<_, io::Error>((first, second))
        });
        guard.finish();
        let (first, second) = ends?;
        let (first_end, first_status) = (first.0, first.1?);
        let second_status = second.1?;
        let (app, log) = match first_end {
            FirstEnd::App => (first_status, second_status),
            FirstEnd::Log => (second_status, first_status),
        };
        Ok(Followed {
            first: first_end,
            app,
            log,
        })
    }

    /// Waits for `child` on a thread and reports how it ended.
    fn wait_on<'scope>(
        scope: &'scope Scope<'scope, '_>,
        which: FirstEnd,
        mut child: Child,
        sender: Sender<End>,
    ) {
        scope.spawn(move || {
            let status = child.wait().map(|status| Status {
                code: status.code(),
            });
            // The receiver is gone when the run has failed.
            drop(sender.send((which, status)));
        });
    }

    fn next_end(receiver: &Receiver<End>) -> io::Result<End> {
        receiver
            .recv()
            .map_err(|_| io::Error::other("a thread that waits for a tool stopped"))
    }
}
