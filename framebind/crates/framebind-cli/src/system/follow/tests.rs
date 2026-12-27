//! `follow`, `supervise` and the guard on real processes: `/bin/sh` stand-ins, a `sleep` that only
//! a signal ends, and a bounded wait on another thread as the one hang guard. A stand-in that
//! must not be signalled is shown by what it prints, never by waiting for a signal that did not
//! come: each prints `TERM` when it is signalled and `done` when its input ends, and a test
//! closes the input only after the guard's `kill` has been posted. No test sleeps or reads the
//! clock.

use std::io::{self, BufRead, BufReader};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use super::guard::{Guard, Stop};
use super::process_id::ProcessId;
use super::{follow, follow_with, supervise};
use crate::system::fake::TempFolder;
use crate::system::{FirstEnd, Followed, Invocation};

/// The most a test waits for a process to end; a run that needs it has failed.
const HANG_GUARD: Duration = Duration::from_secs(60);

const SIGTERM: i32 = 15;

fn shell(folder: &Path, script: &str) -> Invocation {
    Invocation::new("/bin/sh", folder).args(["-c", script])
}

/// A stand-in that runs until a signal ends it.
fn forever(folder: &Path) -> Invocation {
    shell(folder, "exec sleep 600")
}

/// Runs `follow` on another thread and fails when it does not return within [`HANG_GUARD`].
fn followed(app: Invocation, log: Invocation) -> io::Result<Followed> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || drop(sender.send(follow(&app, &log))));
    receiver
        .recv_timeout(HANG_GUARD)
        .expect("follow returned within the hang guard")
}

/// `kill -KILL` of a process the test started, for a test that has already failed.
fn kill_by_id(id: ProcessId) {
    drop(
        Command::new("/bin/kill")
            .args(["-KILL", &id.process()])
            .stderr(Stdio::null())
            .status(),
    );
}

/// Whether `kill -0` finds the process.
fn is_running(id: ProcessId) -> bool {
    Command::new("/bin/kill")
        .args(["-0", &id.process()])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// A `sleep` child of the test in a process group of its own (as the tools of a run are), killed
/// again when the test ends, whatever happened to it.
struct Sleeper(Child);

impl Sleeper {
    fn start() -> Self {
        let child = Command::new("/bin/sh")
            .args(["-c", "exec sleep 600"])
            .stdin(Stdio::null())
            .process_group(0)
            .spawn()
            .expect("sleep starts");
        Self(child)
    }

    fn id(&self) -> u32 {
        self.0.id()
    }

    /// Waits for the child to end, on another thread, within [`HANG_GUARD`].
    fn ended(&mut self) -> ExitStatus {
        let (sender, receiver) = mpsc::channel();
        let id = ProcessId::new(self.0.id()).expect("a child's id");
        std::thread::scope(|scope| {
            let child = &mut self.0;
            scope.spawn(move || drop(sender.send(child.wait())));
            match receiver.recv_timeout(HANG_GUARD) {
                Ok(status) => status.expect("the child is waited for"),
                Err(_) => {
                    kill_by_id(id);
                    panic!("the child did not end within the hang guard");
                }
            }
        })
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

/// A stand-in in a process group of its own that prints `ready` once it traps SIGTERM, `TERM`
/// for each SIGTERM and, when its input ends, `done`. A test reads what it printed after the
/// guard has run, so it sees whether the guard signalled it without waiting for anything.
struct Trapper {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Trapper {
    fn start() -> Self {
        let mut child = Command::new("/bin/sh")
            .args([
                "-c",
                "trap 'echo TERM' TERM; echo ready; IFS= read -r line; echo done",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .expect("the stand-in starts");
        let input = child.stdin.take();
        let mut output = BufReader::new(child.stdout.take().expect("a pipe"));
        let mut first = String::new();
        output.read_line(&mut first).expect("the first line");
        assert_eq!(first.trim(), "ready");
        Self {
            child,
            input,
            output,
        }
    }

    fn id(&self) -> u32 {
        self.child.id()
    }

    /// Closes the input, then returns every line the stand-in printed after `ready`.
    fn printed(mut self) -> Vec<String> {
        drop(self.input.take());
        let lines = (&mut self.output).lines().map_while(Result::ok).collect();
        drop(self.child.wait());
        lines
    }
}

impl Drop for Trapper {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

#[test]
fn an_app_that_ends_stops_the_log() {
    let folder = TempFolder::new("follow-app");
    let ended =
        followed(shell(folder.path(), "exit 3"), forever(folder.path())).expect("both tools run");
    assert_eq!(ended.first, FirstEnd::App);
    assert_eq!(ended.app.code, Some(3));
    assert_eq!(ended.log.code, None, "the log was stopped by a signal");
}

#[test]
fn a_log_that_ends_stops_the_app() {
    let folder = TempFolder::new("follow-log");
    let ended =
        followed(forever(folder.path()), shell(folder.path(), "exit 5")).expect("both tools run");
    assert_eq!(ended.first, FirstEnd::Log);
    assert_eq!(ended.log.code, Some(5));
    assert_eq!(ended.app.code, None, "the app was stopped by a signal");
}

#[test]
fn a_tool_that_cannot_start_stops_the_run() {
    let folder = TempFolder::new("follow-missing");
    let marker = folder.path().join("marker");
    let app = shell(folder.path(), &format!("echo > '{}'", marker.display()));
    let missing = Invocation::new(folder.path().join("no-such-tool"), folder.path());
    let error = followed(app, missing).expect_err("the log cannot start");
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(!marker.exists(), "the app was not started");
}

#[test]
fn a_started_log_ends_if_the_app_fails() {
    let folder = TempFolder::new("follow-app-missing");
    let pipe = folder.path().join("ready");
    let made = Command::new("/usr/bin/mkfifo")
        .arg(&pipe)
        .status()
        .expect("mkfifo runs");
    assert!(made.success());
    // The log tells the test its process id through the pipe, which blocks it until the test
    // reads, and the app's start waits for that, so the log has started when the app fails.
    let log = shell(
        folder.path(),
        &format!("echo $$ > '{}'; exec sleep 600", pipe.display()),
    );
    let missing = folder.path().join("no-such-tool");
    let app = Invocation::new(&missing, folder.path());
    let log_id = std::cell::Cell::new(None);
    let error = follow_with(&app, &log, &|invocation| {
        if invocation.program() == missing {
            let text = std::fs::read_to_string(&pipe).expect("the log's process id");
            log_id.set(Some(ProcessId::parse(&text).expect("a process id")));
        }
        super::unix::start(invocation)
    })
    .expect_err("the app cannot start");
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    // None when the log itself could not start, which answers `NotFound` too.
    let log_id = log_id.get().expect("the log started");
    let leaked = is_running(log_id);
    if leaked {
        kill_by_id(log_id);
    }
    assert!(!leaked, "the log was left running");
}

#[test]
fn an_unsafe_batch_file_never_starts() {
    let folder = TempFolder::new("follow-batch");
    let batch = Invocation::new(folder.path().join("tool.bat"), folder.path()).arg("a&b");
    let error = followed(forever(folder.path()), batch).expect_err("refused");
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn an_unsafe_batch_app_never_starts_the_log() {
    let folder = TempFolder::new("follow-batch-app");
    let marker = folder.path().join("marker");
    let log = shell(folder.path(), &format!("echo > '{}'", marker.display()));
    let batch = Invocation::new(folder.path().join("app.cmd"), folder.path()).arg("a&b");
    let error = followed(batch, log).expect_err("refused");
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(!marker.exists(), "the log was not started");
}

#[test]
fn a_supervised_tool_returns_its_status() {
    let folder = TempFolder::new("supervise");
    let status = supervise(&shell(folder.path(), "exit 4")).expect("the tool runs");
    assert_eq!(status.code, Some(4));
    let missing = Invocation::new(folder.path().join("no-such-tool"), folder.path());
    let error = supervise(&missing).expect_err("nothing to run");
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    let batch = Invocation::new(folder.path().join("tool.bat"), folder.path()).arg("a&b");
    let error = supervise(&batch).expect_err("refused");
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn a_dropped_guard_stops_both_tools() {
    let mut app = Sleeper::start();
    let mut log = Sleeper::start();
    let guard = Guard::arm(app.id(), log.id()).expect("the guard starts");
    // The tool ending closes the guard's pipe, which dropping the guard does.
    drop(guard);
    assert_eq!(ExitStatusExt::signal(&app.ended()), Some(SIGTERM));
    assert_eq!(ExitStatusExt::signal(&log.ended()), Some(SIGTERM));
}

#[test]
fn a_guard_armed_with_one_id_stops_it() {
    let mut tool = Sleeper::start();
    let guard = Guard::arm(tool.id(), tool.id()).expect("the guard starts");
    drop(guard);
    assert_eq!(ExitStatusExt::signal(&tool.ended()), Some(SIGTERM));
}

#[test]
fn a_guard_stops_the_app_alone() {
    let app = Trapper::start();
    let log = Trapper::start();
    let mut guard = Guard::arm(app.id(), log.id()).expect("the guard starts");
    guard.send(Stop::App).expect("the word is written");
    guard.finish();
    assert_eq!(app.printed(), ["TERM", "done"]);
    assert_eq!(log.printed(), ["done"]);
}

#[test]
fn a_guard_stops_the_log_alone() {
    let app = Trapper::start();
    let log = Trapper::start();
    let mut guard = Guard::arm(app.id(), log.id()).expect("the guard starts");
    guard.send(Stop::Log).expect("the word is written");
    guard.finish();
    assert_eq!(log.printed(), ["TERM", "done"]);
    assert_eq!(app.printed(), ["done"]);
}

#[test]
fn a_finished_guard_stops_nothing() {
    let app = Trapper::start();
    let log = Trapper::start();
    let guard = Guard::arm(app.id(), log.id()).expect("the guard starts");
    guard.finish();
    assert_eq!(app.printed(), ["done"]);
    assert_eq!(log.printed(), ["done"]);
}

#[test]
fn a_guard_still_stops_the_other_later() {
    let mut app = Sleeper::start();
    let mut log = Sleeper::start();
    let mut guard = Guard::arm(app.id(), log.id()).expect("the guard starts");
    guard.send(Stop::App).expect("the word is written");
    assert_eq!(ExitStatusExt::signal(&app.ended()), Some(SIGTERM));
    // A later end of the tool still reaches the one that was left running.
    drop(guard);
    assert_eq!(ExitStatusExt::signal(&log.ended()), Some(SIGTERM));
}

/// A tool that has a child of its own in its group, which prints `ready`, `TERM` for each SIGTERM
/// and `done` when the input it shares with the tool ends, on the output it shares too. A
/// background command reads `/dev/null` in place of the shell's input, and dash gives it that before
/// it applies the command's own `<&0`, so the shell keeps its input on descriptor 3 for the child.
struct Parent {
    tool: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Parent {
    fn start() -> Self {
        let mut tool = Command::new("/bin/sh")
            .args([
                "-c",
                "exec 3<&0; \
                 sh -c \"trap 'echo TERM' TERM; echo ready; IFS= read -r line; echo done\" <&3 3<&- & \
                 wait",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .expect("the tool starts");
        let input = tool.stdin.take();
        let mut output = BufReader::new(tool.stdout.take().expect("a pipe"));
        let mut first = String::new();
        output.read_line(&mut first).expect("the first line");
        assert_eq!(first.trim(), "ready");
        Self {
            tool,
            input,
            output,
        }
    }

    /// What the child printed after `ready`, once the shared input ends.
    fn printed(mut self) -> Vec<String> {
        drop(self.input.take());
        let lines = (&mut self.output).lines().map_while(Result::ok).collect();
        drop(self.tool.wait());
        lines
    }
}

impl Drop for Parent {
    fn drop(&mut self) {
        drop(self.tool.kill());
        drop(self.tool.wait());
    }
}

#[test]
fn a_word_stops_the_group_of_its_tool() {
    // The child of a tool stays in the tool's group, so the guard's signal reaches it too.
    let parent = Parent::start();
    let other = Trapper::start();
    let mut guard = Guard::arm(parent.tool.id(), other.id()).expect("the guard starts");
    guard.send(Stop::App).expect("the word is written");
    guard.finish();
    assert_eq!(parent.printed(), ["TERM", "done"]);
    assert_eq!(other.printed(), ["done"]);
    let parent = Parent::start();
    let other = Trapper::start();
    let mut guard = Guard::arm(other.id(), parent.tool.id()).expect("the guard starts");
    guard.send(Stop::Log).expect("the word is written");
    guard.finish();
    assert_eq!(parent.printed(), ["TERM", "done"]);
    assert_eq!(other.printed(), ["done"]);
}

#[test]
fn the_tools_end_stops_each_whole_group() {
    let first = Parent::start();
    let second = Parent::start();
    let guard = Guard::arm(first.tool.id(), second.tool.id()).expect("the guard starts");
    guard.end_like_the_tool();
    assert_eq!(first.printed(), ["TERM", "done"]);
    assert_eq!(second.printed(), ["TERM", "done"]);
}

#[test]
fn only_a_childs_id_may_be_signalled() {
    let largest = i32::MAX.unsigned_abs();
    for id in [0, 1, largest + 1, u32::MAX] {
        let refused = ProcessId::new(id).expect_err("refused");
        assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{id}");
    }
    for text in ["", "0", "1", "-1", "-7", "7 8", "4294967295"] {
        assert!(ProcessId::parse(text).is_err(), "{text:?}");
    }
    let id = ProcessId::parse("2\n").expect("a process id");
    assert_eq!(id, ProcessId::new(2).expect("a process id"));
    assert_eq!((id.process(), id.group()), ("2".into(), "-2".into()));
    assert!(ProcessId::new(largest).is_ok());
}

/// Only 0 is tried: a guard armed with it by a broken rule signals its own group alone.
#[test]
fn a_guard_refuses_the_callers_group() {
    let tool = Sleeper::start();
    assert!(Guard::arm(0, tool.id()).is_err());
    assert!(Guard::arm(tool.id(), 0).is_err());
}

#[test]
fn a_guard_forgets_a_tool_that_ended() {
    for ended in [Stop::App, Stop::Log] {
        let app = Trapper::start();
        let log = Trapper::start();
        let mut guard = Guard::arm(app.id(), log.id()).expect("the guard starts");
        guard.forget(ended).expect("the word is written");
        guard.end_like_the_tool();
        let (forgotten, other) = match ended {
            Stop::App => (app, log),
            Stop::Log => (log, app),
        };
        assert_eq!(forgotten.printed(), ["done"]);
        assert_eq!(other.printed(), ["TERM", "done"]);
    }
}
