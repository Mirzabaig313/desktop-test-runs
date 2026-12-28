//! [`super::System::run_lines_within`] on the real machine.
//!
//! Each output of the tool is read on its own thread, so the wait for a line ends at the deadline
//! even when the tool is silent. The run ends when the tool does, although a process it started may
//! still hold an output open. The reading threads are not joined: such an output would block them.

use std::io::{self, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use super::real::stop;
use super::{Status, read_lines};

/// Lines read but not handed over yet. A full channel makes the tool wait once its pipe is full
/// too.
const MAX_WAITING_LINES: usize = 16;

/// How often to look whether the tool has ended.
const END_POLL_MS: u32 = 10;

/// The same for a run without a limit. Longer, since an app may run for hours.
const END_POLL_UNLIMITED_MS: u32 = 250;

/// How long to go on handing over lines after the tool has ended, when another process keeps an
/// output open.
const MAX_DRAIN_MS: u32 = 500;

/// The name of the reading threads.
const THREAD_NAME: &str = "framebind-lines";

pub(super) type ThreadWork = Box<dyn FnOnce() + Send>;

type Lines = Receiver<io::Result<String>>;

/// Runs `command` until it ends or `limit` is over. A tool that runs on, or whose output cannot be
/// read, is killed.
pub(super) fn run_lines(
    command: Command,
    limit: Option<Duration>,
    each: &mut dyn FnMut(&str),
) -> io::Result<Status> {
    run_lines_with(command, limit, each, &|work| {
        // `std::thread::spawn` panics when no thread can be started, which would leave the tool
        // running.
        let builder = std::thread::Builder::new().name(THREAD_NAME.to_owned());
        builder.spawn(work).map(drop)
    })
}

/// [`run_lines`] with its way to start a thread, which a test can make fail.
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
        stop(&mut child);
    }
    ended
}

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

fn reading(pipe: impl Read + Send + 'static, sender: SyncSender<io::Result<String>>) -> ThreadWork {
    Box::new(move || {
        // Sending fails once the run is over. Reading goes on, so the writer never blocks.
        let read = read_lines(&mut BufReader::new(pipe), &mut |line| {
            drop(sender.send(Ok(line.to_owned())));
        });
        if let Err(error) = read {
            drop(sender.send(Err(error)));
        }
    })
}

/// Hands lines over until the tool ends or the deadline passes.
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
        // Checked before the deadline, so a tool that finished in time is not reported as late.
        if let Some(status) = child.try_wait()? {
            drain(lines, each)?;
            return Ok(Status {
                code: status.code(),
            });
        }
        // `recv_timeout` returns a waiting line even with no time left. A tool that never stops
        // printing is caught by `time_left`.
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

/// Hands over what the tool printed before it ended, for at most [`MAX_DRAIN_MS`].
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

/// The time until `deadline`, or `ErrorKind::TimedOut`.
fn time_left(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
        .ok_or_else(|| io::ErrorKind::TimedOut.into())
}
