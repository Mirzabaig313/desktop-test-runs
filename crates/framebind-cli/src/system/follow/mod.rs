//! [`super::System::follow`] and [`super::System::supervise`] on the real machine: the log and
//! the app run side by side on the tool's terminal until one ends, or one tool runs alone, and
//! none outlives the run.
//!
//! Each tool runs in a process group of its own, so the terminal's Ctrl-C does not reach it and
//! the guard (`guard`) can signal the group by an id that no other process can hold. With
//! `follow`, each tool is waited for on a thread of its own, which reports its end over a
//! channel; the first report ends the wait, the guard stops the other tool, and its report
//! follows. The guard also stops the tools when the tool itself ends first, by a signal or any
//! other way, since the tool installs no signal handler. A tool that ignores SIGTERM keeps the
//! run waiting; a lone signal to the tool then leaves it running, and what the guard does and
//! does not do is in its module. Off Unix there is no guard and both calls are `Unsupported`.

#[cfg(unix)]
mod guard;
#[cfg(unix)]
pub(super) mod process_id;
#[cfg(all(test, unix))]
mod tests;

use std::io;

use super::{Followed, Invocation, Status};

#[cfg(unix)]
pub(super) fn follow(app: &Invocation, log: &Invocation) -> io::Result<Followed> {
    follow_with(app, log, &unix::start)
}

/// [`follow`] with the way a tool is started given, so a test can make one start fail.
#[cfg(unix)]
fn follow_with(
    app: &Invocation,
    log: &Invocation,
    start: &dyn Fn(&Invocation) -> io::Result<std::process::Child>,
) -> io::Result<Followed> {
    use super::refuse_unsafe_batch;

    refuse_unsafe_batch(app)?;
    refuse_unsafe_batch(log)?;
    let mut log_child = start(log)?;
    let mut app_child = match start(app) {
        Ok(child) => child,
        Err(error) => {
            unix::end(&mut log_child);
            return Err(error);
        }
    };
    let guard = match guard::Guard::arm(app_child.id(), log_child.id()) {
        Ok(guard) => guard,
        Err(error) => {
            unix::end(&mut app_child);
            unix::end(&mut log_child);
            return Err(error);
        }
    };
    unix::await_ends(app_child, log_child, guard)
}

#[cfg(unix)]
pub(super) fn supervise(tool: &Invocation) -> io::Result<Status> {
    use super::refuse_unsafe_batch;

    refuse_unsafe_batch(tool)?;
    let mut child = unix::start(tool)?;
    let guard = match guard::Guard::arm(child.id(), child.id()) {
        Ok(guard) => guard,
        Err(error) => {
            unix::end(&mut child);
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

    /// A tool's end as its waiting thread reports it.
    type End = (FirstEnd, io::Result<Status>);

    /// Starts one tool with no standard input, as the leader of a process group of its own; its
    /// output goes to the tool's terminal.
    pub(super) fn start(invocation: &Invocation) -> io::Result<Child> {
        command(invocation)
            .stdin(Stdio::null())
            .process_group(0)
            .spawn()
    }

    /// Stops a tool that started and waits for it. A tool that already ended makes `kill` fail
    /// and the wait only reaps it, so the errors are dropped, as in the port's other runs.
    pub(super) fn end(child: &mut Child) {
        drop(child.kill());
        drop(child.wait());
    }

    /// Waits for both tools: the first to end, then, after the guard stops the other, the second.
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
            // A stop that cannot be written leaves the other tool running, and the wait below
            // with it; the guard's own end, when the tool ends, then stops it.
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

    /// Waits for `child` on a thread of the scope and reports how it ended.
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
            // The receiver is gone only when the run already failed.
            drop(sender.send((which, status)));
        });
    }

    fn next_end(receiver: &Receiver<End>) -> io::Result<End> {
        receiver
            .recv()
            .map_err(|_| io::Error::other("a thread that waits for a tool stopped"))
    }
}
