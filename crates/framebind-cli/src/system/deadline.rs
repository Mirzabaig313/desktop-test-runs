//! [`super::System::run_lines_within`] on the real machine: a tool's run with an end,
//! or with none.
//!
//! Each of the tool's outputs is read on a thread of its own, which hands its lines over a bounded
//! channel, so the wait for the next line ends at the deadline whatever the tool does: silent,
//! talking without end, or running on with its outputs closed. The run ends when the tool does:
//! a process it started may hold an output open after it, and the lines printed until then are
//! handed over for at most [`MAX_DRAIN_MS`] more. The threads are not waited for: one that reads
//! such an output ends with that process or with this one.

use std::io::{self, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use super::{Status, read_lines};

/// The most lines read and not yet handed over. At the bound the reading thread waits, and the
/// tool with it once its pipe is full.
const MAX_WAITING_LINES: usize = 16;

/// The longest wait for a line between two looks at whether the tool has ended.
const END_POLL_MS: u32 = 10;

/// The same for a run with no limit, an app a developer uses for hours: the tool wakes four times a
/// second, and hears of the end at most this late. A line is handed over at once all the same.
const END_POLL_UNLIMITED_MS: u32 = 250;

/// The longest the lines of a tool that has ended are still handed over, when an output of it
/// stays open.
const MAX_DRAIN_MS: u32 = 500;

/// The name of each reading thread; a run has two.
const THREAD_NAME: &str = "framebind-lines";

/// What a reading thread does, for [`run_lines_with`].
pub(super) type ThreadWork = Box<dyn FnOnce() + Send>;

/// The lines on their way from the reading threads.
type Lines = Receiver<io::Result<String>>;

/// Runs `command` for at most `limit`, or with none until it ends, each line of its two outputs handed to `each`. A tool
/// that is still running then, or whose output cannot be read, is killed and waited for.
pub(super) fn run_lines(
    command: Command,
    limit: Option<Duration>,
    each: &mut dyn FnMut(&str),
) -> io::Result<Status> {
    run_lines_with(command, limit, each, &|work| {
        // `std::thread::spawn` would panic when the system has no thread left, and leave the
        // tool running.
        let builder = std::thread::Builder::new().name(THREAD_NAME.to_owned());
        builder.spawn(work).map(drop)
    })
}

/// [`run_lines`] with the way a thread is started given, so a test can make one start fail.
pub(super) fn run_lines_with(
    mut command: Command,
    limit: Option<Duration>,
    each: &mut dyn FnMut(&str),
    start: &dyn Fn(ThreadWork) -> io::Result<()>,
) -> io::Result<Status> {
    let deadline = limit.map(|limit| Instant::now() + limit);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let ended = start_readers(&mut child, start)
        .and_then(|lines| hand_over(&mut child, &lines, deadline, each));
    if ended.is_err() {
        // The first error is the one to report; a child that already ended makes kill fail, and
        // the wait only reaps it.
        drop(child.kill());
        drop(child.wait());
    }
    ended
}

/// Starts a reading thread for each output of `child`.
fn start_readers(
    child: &mut Child,
    start: &dyn Fn(ThreadWork) -> io::Result<()>,
) -> io::Result<Lines> {
    let (sender, lines) = mpsc::sync_channel(MAX_WAITING_LINES);
    if let Some(output) = child.stdout.take() {
        start(reading(output, sender.clone()))?;
    }
    if let Some(error) = child.stderr.take() {
        start(reading(error, sender))?;
    }
    Ok(lines)
}

/// The work of a thread that reads the lines of `pipe` to the pipe's end.
fn reading(pipe: impl Read + Send + 'static, sender: SyncSender<io::Result<String>>) -> ThreadWork {
    Box::new(move || {
        // The receiver is gone only when the run is over; the rest is read and dropped, so the
        // writer never blocks.
        let read = read_lines(&mut BufReader::new(pipe), &mut |line| {
            drop(sender.send(Ok(line.to_owned())));
        });
        if let Err(error) = read {
            drop(sender.send(Err(error)));
        }
    })
}

/// Hands every line to `each` until the tool ends, and then those it left; the deadline ends a
/// tool that has not.
fn hand_over(
    child: &mut Child,
    lines: &Lines,
    deadline: Option<Instant>,
    each: &mut dyn FnMut(&str),
) -> io::Result<Status> {
    let poll_ms = if deadline.is_some() {
        END_POLL_MS
    } else {
        END_POLL_UNLIMITED_MS
    };
    let poll = Duration::from_millis(poll_ms.into());
    loop {
        // The end comes before the deadline, so a tool that made it is not reported as late.
        if let Some(status) = child.try_wait()? {
            drain(lines, each)?;
            return Ok(Status {
                code: status.code(),
            });
        }
        // A line that waits is received with no time left too, so a tool that never stops
        // talking is caught here and not by the receive.
        let wait = match deadline {
            Some(deadline) => time_left(deadline)?.min(poll),
            None => poll,
        };
        match lines.recv_timeout(wait) {
            Ok(line) => each(&line?),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(wait),
        }
    }
}

/// Hands over what the ended tool had printed: to the end of both outputs, or for
/// [`MAX_DRAIN_MS`] when another process keeps one open.
fn drain(lines: &Lines, each: &mut dyn FnMut(&str)) -> io::Result<()> {
    let end = Instant::now() + Duration::from_millis(MAX_DRAIN_MS.into());
    while let Ok(left) = time_left(end) {
        match lines.recv_timeout(left) {
            Ok(line) => each(&line?),
            Err(_) => return Ok(()),
        }
    }
    Ok(())
}

/// The time to the deadline; none left is `ErrorKind::TimedOut`.
fn time_left(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
        .ok_or_else(|| io::ErrorKind::TimedOut.into())
}
