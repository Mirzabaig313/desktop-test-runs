//! The system port: everything the tool asks of the operating system (variables, files, the
//! current folder, running a tool, the prompt's line) goes through [`System`], so every unit
//! test runs on the fake (`fake.rs`) with no device, no network and no real tool.
//!
//! The host operating system is a value of the port ([`Os`]), and every path rule built on it
//! (the `PATH` separator, absolute entries, `.exe` and `.bat` names) is the tool's own code in
//! `tools`, so the Windows rules run in unit tests on any machine. In non-test code `real.rs` is
//! the one place that reads the host's own rules (`std::env`, `std::fs`, `std::process`,
//! `cfg(unix)`), besides `main`'s `std::env::args_os` for the arguments; test code also uses
//! `std::fs` and `std::env::temp_dir` for its fixtures and temporary folders.
//!
//! A batch file (`.bat` or `.cmd`) whose path or any argument fails [`is_batch_safe`] never
//! starts: both ports answer `ErrorKind::InvalidInput` before the run, so the check of
//! `cmd.exe`'s special characters holds for every caller.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the commands that use the port land in their own tasks"
    )
)]

mod deadline;
mod follow;
mod real;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::ffi::OsString;
use std::io::{self, BufRead, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) use real::RealSystem;

use crate::output;

/// The most bytes [`System::read`] reads from one file; a longer file is refused, not cut, so
/// a cut properties file never reads as a different file.
pub(crate) const MAX_READ_BYTES: u64 = 1024 * 1024;

/// The most bytes [`System::run`] keeps of a tool's standard output, and of its standard error;
/// the rest is read and dropped, so a talkative tool never blocks on a full pipe.
pub(crate) const MAX_CAPTURE_BYTES: usize = 1024 * 1024;

/// The most bytes of one line [`System::run_lines`] hands over; the rest of a longer line is read
/// and dropped, so no single line grows without bound.
pub(crate) const MAX_LINE_BYTES: usize = 64 * 1024;

/// The most bytes [`System::read_line`] reads for one answer to a prompt.
pub(crate) const MAX_INPUT_LINE_BYTES: u64 = 1024;

/// The longest [`System::run_lines_within`] waits for a desktop app's check run (`--check`), as
/// `scripts/build-desktop.sh` does (`BUILD_DESKTOP_TIMEOUT_S`).
pub(crate) const MAX_CHECK_RUN_MS: u32 = 20_000;

/// The operating system whose rules a path, a tool name or a variable follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::enum_variant_names,
    reason = "MacOs is the system's own name, as the plan and the docs write it"
)]
pub(crate) enum Os {
    MacOs,
    Linux,
    Windows,
}

impl Os {
    /// The three systems the tool runs on, for tests that check each.
    #[cfg(test)]
    pub(crate) const ALL: [Self; 3] = [Self::MacOs, Self::Linux, Self::Windows];
}

/// One run of a tool: its absolute path, its arguments, its working folder, the variables set
/// and removed on top of the tool's own environment, and whether a streamed run shares the
/// tool's standard input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Invocation {
    program: PathBuf,
    arguments: Vec<OsString>,
    folder: PathBuf,
    variables_set: Vec<(String, OsString)>,
    variables_removed: Vec<String>,
    /// Set by [`Invocation::without_input`].
    input_closed: bool,
}

impl Invocation {
    /// A run of `program` (an absolute path, as a lookup of `tools` returns it) in `folder`,
    /// with no arguments.
    pub(crate) fn new(program: impl Into<PathBuf>, folder: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            arguments: Vec::new(),
            folder: folder.into(),
            variables_set: Vec::new(),
            variables_removed: Vec::new(),
            input_closed: false,
        }
    }

    /// Adds one argument, as `std::process::Command::arg` does.
    pub(crate) fn arg(mut self, argument: impl Into<OsString>) -> Self {
        self.arguments.push(argument.into());
        self
    }

    /// Adds arguments in order, as `std::process::Command::args` does.
    pub(crate) fn args(mut self, arguments: impl IntoIterator<Item = impl Into<OsString>>) -> Self {
        self.arguments.extend(arguments.into_iter().map(Into::into));
        self
    }

    /// Sets variable `name` to `value` for this run.
    pub(crate) fn set(mut self, name: &str, value: impl Into<OsString>) -> Self {
        self.variables_set.push((name.to_owned(), value.into()));
        self
    }

    /// Removes variable `name` from this run's environment.
    pub(crate) fn remove(mut self, name: &str) -> Self {
        self.variables_removed.push(name.to_owned());
        self
    }

    /// Gives a streamed run no standard input, so it reads nothing the developer typed or piped
    /// to the tool. [`System::run`] and [`System::capture_output`] never give one.
    pub(crate) fn without_input(mut self) -> Self {
        self.input_closed = true;
        self
    }

    /// Whether a streamed run reads the tool's own standard input.
    pub(crate) fn reads_input(&self) -> bool {
        !self.input_closed
    }

    pub(crate) fn program(&self) -> &Path {
        &self.program
    }

    pub(crate) fn arguments(&self) -> &[OsString] {
        &self.arguments
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    pub(crate) fn variables_set(&self) -> &[(String, OsString)] {
        &self.variables_set
    }

    pub(crate) fn variables_removed(&self) -> &[String] {
        &self.variables_removed
    }

    /// The program and its arguments as one line, as `-v` prints it: an argument that is empty
    /// or holds a blank or a double quote is shown in double quotes, with `\"` inside.
    pub(crate) fn command_line(&self) -> String {
        let mut line = self.program.to_string_lossy().into_owned();
        for argument in &self.arguments {
            let text = argument.to_string_lossy();
            line.push(' ');
            if text.is_empty() || text.contains([' ', '\t', '"']) {
                line.push('"');
                line.push_str(&text.replace('"', "\\\""));
                line.push('"');
            } else {
                line.push_str(&text);
            }
        }
        line
    }
}

/// How a tool's run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Status {
    /// The exit code; none when a signal ended the tool.
    pub(crate) code: Option<i32>,
}

impl Status {
    /// Whether the tool exited with 0.
    pub(crate) const fn succeeded(self) -> bool {
        matches!(self.code, Some(0))
    }
}

/// What a captured run left: its status, and its standard output and error, each cut at
/// [`MAX_CAPTURE_BYTES`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Captured {
    pub(crate) status: Status,
    pub(crate) output: Vec<u8>,
    pub(crate) error: Vec<u8>,
}

impl Captured {
    /// The standard output's lines, decoded leniently, each without its `\r`.
    pub(crate) fn output_lines(&self) -> Vec<String> {
        lines(&self.output)
    }

    /// The standard error's lines, decoded leniently, each without its `\r`.
    pub(crate) fn error_lines(&self) -> Vec<String> {
        lines(&self.error)
    }
}

/// `bytes` split at `\n`, with a line's trailing `\r` removed, as a Windows tool ends its lines.
fn lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
        .collect()
}

/// The mode of a file or folder that every user of a machine may use, for [`System::set_mode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SharedMode {
    /// 755: a folder, or a file that runs.
    Runs,
    /// 644: any other file.
    Reads,
}

/// Where a standard error goes in [`System::run_lines`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorTo {
    /// Kept in the result, up to [`MAX_CAPTURE_BYTES`].
    Kept,
    /// The tool's own terminal, unchanged.
    Terminal,
}

/// Which of the two tools of [`System::follow`] ended first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FirstEnd {
    /// The app ended (or was ended from outside); the log was stopped.
    App,
    /// The log ended; the app was stopped.
    Log,
}

/// How a [`System::follow`] ended: which tool ended first, and how each ended. The tool that
/// was stopped ended by a signal, so its `code` is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Followed {
    pub(crate) first: FirstEnd,
    pub(crate) app: Status,
    pub(crate) log: Status,
}

/// What the tool asks of the operating system. The real port is [`RealSystem`]; tests use the
/// fake in `fake.rs`.
pub(crate) trait System {
    /// The operating system whose rules apply.
    fn os(&self) -> Os;

    /// Environment variable `name`, as set; an empty value is returned as it is.
    fn var(&self, name: &str) -> Option<OsString>;

    /// The folder the tool was started in.
    fn current_dir(&self) -> io::Result<PathBuf>;

    /// The whole file at `path`; a file over [`MAX_READ_BYTES`] is refused with
    /// `ErrorKind::FileTooLarge`.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// The real path of `path`: absolute, with every link followed and no `.` or `..` left, as
    /// `std::fs::canonicalize` gives it (on Windows a junction is followed too). Nothing at the
    /// path, or at a link's target, is `ErrorKind::NotFound`.
    fn resolve(&self, path: &Path) -> io::Result<PathBuf>;

    /// Whether anything exists at `path`.
    fn exists(&self, path: &Path) -> bool;

    /// Whether `path` is a file.
    fn is_file(&self, path: &Path) -> bool;

    /// Whether `path` is a file that runs: on macOS and Linux one with an executable mode bit,
    /// on Windows any file.
    fn is_executable(&self, path: &Path) -> bool;

    /// The names in folder `path`, sorted.
    fn list_dir(&self, path: &Path) -> io::Result<Vec<OsString>>;

    /// Runs `invocation` with no standard input and captures what it prints.
    fn run(&self, invocation: &Invocation) -> io::Result<Captured>;

    /// Runs `invocation` with no standard input, capturing its standard output while its
    /// standard error goes to the tool's own terminal unchanged, so a tool's errors and its
    /// waits (cargo's "Blocking waiting for file lock") reach the developer as they happen. The
    /// result's `error` is empty.
    fn capture_output(&self, invocation: &Invocation) -> io::Result<Captured>;

    /// Runs `invocation` with no standard input and hands each line of its standard output, up to
    /// [`MAX_LINE_BYTES`] of it, to `each` as it is read, so an output of any size (a symbol
    /// table, a disassembly) is seen whole and never held. Standard error goes where `error`
    /// says; the result's `output` is empty and its `error` empty for [`ErrorTo::Terminal`].
    fn run_lines(
        &self,
        invocation: &Invocation,
        error: ErrorTo,
        each: &mut dyn FnMut(&str),
    ) -> io::Result<Captured>;

    /// Runs `invocation` with no standard input for at most `limit_ms` milliseconds, or for as long
    /// as it takes when there is no limit, and hands each
    /// line of its standard output and of its standard error, up to [`MAX_LINE_BYTES`] of it, to
    /// `each` as it is read: the lines of one output in their order, the two outputs mixed as they
    /// come. The run ends when the started process does, with its status, also when a process it
    /// started holds an output open: what was printed until then is handed over, for a short
    /// fixed time. A run that has not ended by the limit is stopped, waited for and reported as
    /// `ErrorKind::TimedOut`; the lines before it were handed over. Only the started process is
    /// stopped, not one it started itself.
    fn run_lines_within(
        &self,
        invocation: &Invocation,
        limit_ms: Option<u32>,
        each: &mut dyn FnMut(&str),
    ) -> io::Result<Status>;

    /// The length in bytes of the file at `path`. Anything but a file, a link too, is
    /// `ErrorKind::InvalidInput`.
    fn file_size(&self, path: &Path) -> io::Result<u64>;

    /// Exactly `length` bytes from `offset` of the file at `path`, so a file of any size is read
    /// in parts. A file that ends sooner is `ErrorKind::UnexpectedEof`; a length over
    /// [`MAX_READ_BYTES`], or anything but a file, a link too, is `ErrorKind::InvalidInput`.
    fn read_at(&self, path: &Path, offset: u64, length: usize) -> io::Result<Vec<u8>>;

    /// Copies the file at `from` to a new file at `to`, with its read, write and execute bits on
    /// macOS and Linux. Anything already at `to`, a file, a folder or a link
    /// (which is not followed, even when it points nowhere), is refused with
    /// `ErrorKind::AlreadyExists` and left as it is; a copy that fails part way is removed.
    /// Anything but a file at `from`, a link too, is `ErrorKind::InvalidInput`, and a file that
    /// grew or shrank meanwhile `ErrorKind::InvalidData`.
    fn copy_file(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Runs `invocation`, which starts a server that stays after it, to its end, with no standard
    /// input and what it prints thrown away. On Windows it is handed nothing the tool holds open:
    /// a program there passes on what it was handed, so the server would keep the tool's own
    /// output open, and whoever reads that output to its end would wait for as long as the server
    /// runs. It then has no output at all there, which `adb` takes and `cmd.exe` does not.
    fn start_server(&self, invocation: &Invocation) -> io::Result<Status>;

    /// Runs `invocation` on the tool's own terminal: its output reaches the developer unchanged,
    /// and it reads the tool's standard input unless it was made [`Invocation::without_input`].
    fn stream(&self, invocation: &Invocation) -> io::Result<Status>;

    /// Runs `log`, then `app`, together on the tool's own terminal (both without standard
    /// input), until one of them ends; the other is stopped, and both are waited for, so no
    /// process of the run is left behind. The log starts first, so the app's first lines are in
    /// it. A tool that cannot start is an error, and the one that did start is stopped.
    ///
    /// The tool has no signal handler, so a Ctrl-C reaches the run as the end of the tool itself.
    /// The real port keeps a guard process that stops both tools when the tool ends in any way,
    /// a signal sent to the tool alone included.
    fn follow(&self, app: &Invocation, log: &Invocation) -> io::Result<Followed>;

    /// Runs `tool` on the tool's own terminal like [`System::stream`], with no standard input,
    /// in a process group of its own and under the same guard as [`System::follow`]: a signal
    /// that ends the tool alone ends `tool` too.
    fn supervise(&self, tool: &Invocation) -> io::Result<Status>;

    /// Writes `bytes` to `path`, replacing a file there.
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Replaces the file at `path` with `bytes` whole: the bytes go to a new temporary file in
    /// the same folder, which is then renamed over `path`, so a failure leaves the old file or
    /// the new one, never a part of either, and removes the temporary file. The new file keeps
    /// the old one's permissions; a file that is a link or read-only is refused and left as it is.
    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Writes `bytes` to a new file at `path`. Anything already there, a file, a folder or a
    /// link (which is not followed, even when it points nowhere), is refused with
    /// `ErrorKind::AlreadyExists` and left as it is.
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Creates folder `path` and its missing parents.
    fn create_dir_all(&self, path: &Path) -> io::Result<()>;

    /// Writes `bytes` to a new file at `path` that only its owner can read or write (mode 0600
    /// on macOS and Linux), for text the tool must keep off other users' reach, such as a
    /// provisioning profile's entitlements. Anything already there is refused with
    /// `ErrorKind::AlreadyExists`, as [`System::write_new`] does.
    fn write_private(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Makes a new folder beside `path`, hidden and named after it and this run, that no other run has,
    /// and returns it. The folder `path` is in must exist.
    fn make_work_folder(&self, path: &Path) -> io::Result<PathBuf>;

    /// Renames the file or folder at `from` to `to`, on one file system. A file at `to` is replaced
    /// when `from` is a file; a folder that is not empty there is `ErrorKind::DirectoryNotEmpty` or
    /// `ErrorKind::AlreadyExists`, and nothing changes. A link at either end is renamed or replaced
    /// itself, never followed.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Removes file `path`; a file that is not there is already removed.
    fn remove_file(&self, path: &Path) -> io::Result<()>;

    /// Removes folder `path` and everything in it; nothing there is already done. A link at
    /// `path` is removed itself and never followed.
    fn remove_dir_all(&self, path: &Path) -> io::Result<()>;

    /// Gives file `path` the executable bits on macOS and Linux; does nothing on Windows.
    fn set_executable(&self, path: &Path) -> io::Result<()>;

    /// Gives the file or folder at `path` the mode `mode` names on macOS and Linux, whatever the
    /// developer's umask is; does nothing on Windows. A link is refused, never followed.
    fn set_mode(&self, path: &Path, mode: SharedMode) -> io::Result<()>;

    /// One line of standard input, read by [`read_answer`]: at most [`MAX_INPUT_LINE_BYTES`]
    /// of it kept, the rest of the line read and dropped; none at the end of input.
    fn read_line(&self) -> io::Result<Option<String>>;

    /// Waits for `duration` between two tries of one step. The fake records the duration and
    /// returns at once, so no test waits on a clock.
    fn pause(&self, duration: Duration);
}

/// Prints `invocation`'s command line on standard error when `-v` was given, so standard
/// output keeps only the command's own results.
pub(crate) fn announce(invocation: &Invocation, verbose: bool) {
    if verbose {
        output::write_error(&format!("{}\n", invocation.command_line()));
    }
}

/// Reads `reader` to its end, keeping its first `max` bytes and dropping the rest, so the
/// writer at the other end of a pipe never blocks.
pub(crate) fn read_capped(reader: &mut impl Read, max: usize) -> io::Result<Vec<u8>> {
    let mut kept = Vec::new();
    let mut chunk = [0_u8; 8192];
    loop {
        let count = match reader.read(&mut chunk) {
            Ok(0) => return Ok(kept),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        let room = max.saturating_sub(kept.len());
        kept.extend_from_slice(&chunk[..count.min(room)]);
    }
}

/// Hands each line of `input` to `each`, without its line ending (`\n`, `\r\n`) and decoded
/// leniently. A line longer than [`MAX_LINE_BYTES`] is cut there and the rest of it read and
/// dropped, so the next line is whole.
pub(crate) fn read_lines(input: &mut impl BufRead, each: &mut dyn FnMut(&str)) -> io::Result<()> {
    let bound = u64::try_from(MAX_LINE_BYTES).unwrap_or(u64::MAX);
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = input.by_ref().take(bound).read_until(b'\n', &mut line)?;
        if read == 0 {
            return Ok(());
        }
        if !line.ends_with(b"\n") && line.len() >= MAX_LINE_BYTES {
            drop_rest_of_line(input)?;
        }
        let text = String::from_utf8_lossy(&line);
        each(text.trim_end_matches(['\n', '\r']));
    }
}

/// Reads and drops what is left of a line.
fn drop_rest_of_line(input: &mut impl BufRead) -> io::Result<()> {
    let mut dropped = Vec::new();
    loop {
        dropped.clear();
        let count = input
            .by_ref()
            .take(MAX_INPUT_LINE_BYTES)
            .read_until(b'\n', &mut dropped)?;
        if count == 0 || dropped.ends_with(b"\n") {
            return Ok(());
        }
    }
}

/// The refusal of a file over [`MAX_READ_BYTES`], shared by the real port and the fake.
fn too_large() -> io::Error {
    io::Error::new(
        io::ErrorKind::FileTooLarge,
        "the file is larger than the tool reads",
    )
}

/// The refusal of a ranged read longer than [`MAX_READ_BYTES`], shared by the real port and the
/// fake.
fn check_read_length(length: usize) -> io::Result<()> {
    match u64::try_from(length) {
        Ok(length) if length <= MAX_READ_BYTES => Ok(()),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a read of more bytes than the tool reads at once",
        )),
    }
}

/// The characters `cmd.exe` gives a meaning inside a batch file's arguments, and the line
/// breaks that end its command.
pub(crate) const BATCH_SPECIAL_CHARACTERS: [char; 10] =
    ['%', '"', '^', '&', '|', '<', '>', '!', '\n', '\r'];

/// Whether `text` can reach a batch file: UTF-8 (so it can be checked) and free of
/// [`BATCH_SPECIAL_CHARACTERS`]. `cmd.exe` decodes a batch file's arguments in its own way, so
/// such a text is refused whatever the standard library's quoting does with it; a `;` stays
/// inside its argument (`platforms;android-36`).
pub(crate) fn is_batch_safe(text: &OsStr) -> bool {
    text.to_str()
        .is_some_and(|text| !text.contains(BATCH_SPECIAL_CHARACTERS))
}

/// Refuses `invocation` when its program is a batch file (`.bat` or `.cmd`, any case) and its
/// path or one of its arguments is not [`is_batch_safe`]. Both ports call it before a run.
fn refuse_unsafe_batch(invocation: &Invocation) -> io::Result<()> {
    let is_batch = invocation
        .program()
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("bat") || extension.eq_ignore_ascii_case("cmd")
        });
    let safe = !is_batch
        || (is_batch_safe(invocation.program().as_os_str())
            && invocation
                .arguments()
                .iter()
                .all(|argument| is_batch_safe(argument)));
    if safe {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "a batch file's path or argument holds a character cmd.exe gives a meaning",
    ))
}

/// Reads one answer line from `input`: its first [`MAX_INPUT_LINE_BYTES`] bytes are kept, the
/// rest of the line is read and dropped so it never becomes the next answer, and the line
/// ending (`\n`, `\r\n`) is removed. Bytes that are not UTF-8 are replaced, so such an
/// answer reads as no `y`. None at the end of input.
pub(crate) fn read_answer(input: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut kept = Vec::new();
    let read = input
        .by_ref()
        .take(MAX_INPUT_LINE_BYTES)
        .read_until(b'\n', &mut kept)?;
    if read == 0 {
        return Ok(None);
    }
    if !kept.ends_with(b"\n") {
        let mut dropped = Vec::new();
        loop {
            dropped.clear();
            let count = input
                .by_ref()
                .take(MAX_INPUT_LINE_BYTES)
                .read_until(b'\n', &mut dropped)?;
            if count == 0 || dropped.ends_with(b"\n") {
                break;
            }
        }
    }
    let text = String::from_utf8_lossy(&kept);
    Ok(Some(text.trim_end_matches(['\n', '\r']).to_owned()))
}
