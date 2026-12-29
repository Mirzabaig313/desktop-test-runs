//! Everything the tool asks of the operating system goes through [`System`], so unit tests run on a
//! fake machine (`fake.rs`).
//!
//! The operating system is a value of the port ([`Os`]). Path rules that depend on it are in
//! `tools`, which lets the rules of all three systems be tested on any machine.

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

/// The largest file [`System::read`] takes. A larger one is refused, not cut.
pub(crate) const MAX_READ_BYTES: u64 = 1024 * 1024;

/// How much [`System::run`] keeps of each output. The rest is read and dropped, so the tool does
/// not block.
pub(crate) const MAX_CAPTURE_BYTES: usize = 1024 * 1024;

/// How much [`System::run_lines`] hands over of one line. The rest of the line is dropped.
pub(crate) const MAX_LINE_BYTES: usize = 64 * 1024;

/// How much [`System::read_line`] keeps of one line.
pub(crate) const MAX_INPUT_LINE_BYTES: u64 = 1024;

/// The time limit of a desktop app's check run (`--check`). `scripts/build-desktop.sh` has the same
/// (`BUILD_DESKTOP_TIMEOUT_S`).
pub(crate) const MAX_CHECK_RUN_MS: u32 = 20_000;

/// The operating system whose rules apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(clippy::enum_variant_names, reason = "macOS is the system's name")]
pub(crate) enum Os {
    MacOs,
    Linux,
    Windows,
}

impl Os {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 3] = [Self::MacOs, Self::Linux, Self::Windows];
}

/// One run of a tool. The variables are set and removed on top of the inherited environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Invocation {
    program: PathBuf,
    arguments: Vec<OsString>,
    folder: PathBuf,
    variables_set: Vec<(String, OsString)>,
    variables_removed: Vec<String>,
    /// See [`Invocation::without_input`].
    input_closed: bool,
    /// See [`Invocation::without_output`].
    output_dropped: bool,
}

impl Invocation {
    /// `program` is an absolute path.
    pub(crate) fn new(program: impl Into<PathBuf>, folder: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            arguments: Vec::new(),
            folder: folder.into(),
            variables_set: Vec::new(),
            variables_removed: Vec::new(),
            input_closed: false,
            output_dropped: false,
        }
    }

    pub(crate) fn arg(mut self, argument: impl Into<OsString>) -> Self {
        self.arguments.push(argument.into());
        self
    }

    pub(crate) fn args(mut self, arguments: impl IntoIterator<Item = impl Into<OsString>>) -> Self {
        self.arguments.extend(arguments.into_iter().map(Into::into));
        self
    }

    pub(crate) fn set(mut self, name: &str, value: impl Into<OsString>) -> Self {
        self.variables_set.push((name.to_owned(), value.into()));
        self
    }

    pub(crate) fn remove(mut self, name: &str) -> Self {
        self.variables_removed.push(name.to_owned());
        self
    }

    /// Keeps a streamed run away from the tool's standard input. Runs that are captured never have
    /// it.
    pub(crate) fn without_input(mut self) -> Self {
        self.input_closed = true;
        self
    }

    /// Whether a streamed run reads the tool's standard input.
    pub(crate) fn reads_input(&self) -> bool {
        !self.input_closed
    }

    /// Throws both outputs of a streamed run away, for a tool that names a person. It can still
    /// open the terminal itself, as `gpg` does to ask for a passphrase.
    pub(crate) fn without_output(mut self) -> Self {
        self.output_dropped = true;
        self
    }

    /// Whether a streamed run writes on the terminal.
    pub(crate) fn shows_output(&self) -> bool {
        !self.output_dropped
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

    /// The command line as `-v` prints it. For reading, not for a shell.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Status {
    /// `None` when a signal ended the tool.
    pub(crate) code: Option<i32>,
}

impl Status {
    pub(crate) const fn succeeded(self) -> bool {
        matches!(self.code, Some(0))
    }
}

/// The result of a captured run. Each output is cut at [`MAX_CAPTURE_BYTES`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Captured {
    pub(crate) status: Status,
    pub(crate) output: Vec<u8>,
    pub(crate) error: Vec<u8>,
}

impl Captured {
    /// Invalid UTF-8 is replaced, and `\r` is dropped at the end of a line.
    pub(crate) fn output_lines(&self) -> Vec<String> {
        lines(&self.output)
    }

    /// As [`Self::output_lines`].
    pub(crate) fn error_lines(&self) -> Vec<String> {
        lines(&self.error)
    }
}

/// `str::lines` drops one `\r` before the line feed. A second one goes here.
fn lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
        .collect()
}

/// The mode of a file or a folder that all users of the machine may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SharedMode {
    /// 755, for a folder or a program.
    Runs,
    /// 644, for any other file.
    Reads,
}

/// What is at a path. A Windows junction is a link too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryKind {
    File,
    Folder,
    Link,
    /// Such as a named pipe or a device.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorTo {
    /// Kept in the result, up to [`MAX_CAPTURE_BYTES`].
    Kept,
    /// Shown on the terminal.
    Terminal,
}

/// Which tool of [`System::follow`] ended first. The other one was stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(any(unix, test)),
    expect(dead_code, reason = "`System::follow` is `Unsupported` on Windows")
)]
pub(crate) enum FirstEnd {
    App,
    Log,
}

/// How both tools of [`System::follow`] ended. The one that was stopped has no exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Followed {
    pub(crate) first: FirstEnd,
    pub(crate) app: Status,
    pub(crate) log: Status,
}

/// The operating system. [`RealSystem`] is the real one.
pub(crate) trait System {
    fn os(&self) -> Os;

    /// An empty value is returned as it is.
    fn var(&self, name: &str) -> Option<OsString>;

    /// The folder the tool was started in.
    fn current_dir(&self) -> io::Result<PathBuf>;

    /// Reads the whole file. One over [`MAX_READ_BYTES`] is `ErrorKind::FileTooLarge`.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// The absolute path with every link and Windows junction followed. A missing target is
    /// `ErrorKind::NotFound`.
    fn resolve(&self, path: &Path) -> io::Result<PathBuf>;

    fn exists(&self, path: &Path) -> bool;

    fn is_file(&self, path: &Path) -> bool;

    /// What is at `path` itself: a link is not followed.
    fn kind(&self, path: &Path) -> io::Result<EntryKind>;

    /// Whether `path` is a file with an executable bit. On Windows any file is.
    fn is_executable(&self, path: &Path) -> bool;

    /// The names in folder `path`, sorted.
    fn list_dir(&self, path: &Path) -> io::Result<Vec<OsString>>;

    /// Runs a tool and captures both outputs.
    fn run(&self, invocation: &Invocation) -> io::Result<Captured>;

    /// Runs a tool and captures its standard output. Its errors stay on the terminal, such as
    /// cargo's "Blocking waiting for file lock".
    fn capture_output(&self, invocation: &Invocation) -> io::Result<Captured>;

    /// Runs a tool and hands each line of its standard output to `each`, so an output of any size
    /// is never held. A line is cut at [`MAX_LINE_BYTES`]. The result's `output` is empty.
    fn run_lines(
        &self,
        invocation: &Invocation,
        error: ErrorTo,
        each: &mut dyn FnMut(&str),
    ) -> io::Result<Captured>;

    /// Runs a tool for at most `limit_ms` and hands each line of both outputs to `each`.
    ///
    /// The run ends when the started process does, also when a child of it still holds an output
    /// open. At the limit the process is killed, but not its children, and the result is
    /// `ErrorKind::TimedOut`.
    fn run_lines_within(
        &self,
        invocation: &Invocation,
        limit_ms: Option<u32>,
        each: &mut dyn FnMut(&str),
    ) -> io::Result<Status>;

    /// The length of a file. Anything else, a link too, is `ErrorKind::InvalidInput`.
    fn file_size(&self, path: &Path) -> io::Result<u64>;

    /// Reads exactly `length` bytes at `offset`.
    ///
    /// A file that ends sooner is `ErrorKind::UnexpectedEof`. A length over [`MAX_READ_BYTES`], or
    /// a path that is not a file or is a link, is `ErrorKind::InvalidInput`.
    fn read_at(&self, path: &Path, offset: u64, length: usize) -> io::Result<Vec<u8>>;

    /// Copies a file with its permission bits to a path where nothing is yet.
    ///
    /// Anything at `to`, even a link that points nowhere, is `ErrorKind::AlreadyExists`. A link or
    /// a folder at `from` is `ErrorKind::InvalidInput`, and a file whose length changes meanwhile
    /// `ErrorKind::InvalidData`. A copy that fails is removed.
    fn copy_file(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Runs a tool that leaves a server running, with its output thrown away.
    ///
    /// On Windows a child passes inherited handles on, so the server would hold the tool's own
    /// output open and whoever reads it would wait. The run therefore inherits none there. `adb`
    /// takes that, `cmd.exe` does not.
    fn start_server(&self, invocation: &Invocation) -> io::Result<Status>;

    /// Runs a tool on the terminal. It reads standard input unless [`Invocation::without_input`]
    /// was called, and shows its output unless [`Invocation::without_output`] was.
    fn stream(&self, invocation: &Invocation) -> io::Result<Status>;

    /// Runs `log` and `app` on the terminal until one of them ends, then stops the other.
    ///
    /// The log starts first, so it has the app's first lines. The tool has no signal handler. A
    /// guard process stops both when the tool itself ends, also by a signal.
    fn follow(&self, app: &Invocation, log: &Invocation) -> io::Result<Followed>;

    /// Runs one tool on the terminal under the guard of [`System::follow`].
    fn supervise(&self, tool: &Invocation) -> io::Result<Status>;

    /// Writes a file, replacing the one that is there.
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Replaces a file through a temporary file and a rename, so a failure never leaves half of it.
    /// Keeps the permissions. A link or a read-only file is refused.
    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Writes a new file. Anything at `path`, even a link that points nowhere, is
    /// `ErrorKind::AlreadyExists`.
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    fn create_dir_all(&self, path: &Path) -> io::Result<()>;

    fn write_private(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Makes a hidden folder beside `path` that no other run uses. The parent must exist.
    fn make_work_folder(&self, path: &Path) -> io::Result<PathBuf>;

    /// Renames a file or a folder. Replaces a file at `to`, but not a folder that holds something.
    /// Links are not followed.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Removes a file, if it is there.
    fn remove_file(&self, path: &Path) -> io::Result<()>;

    /// Removes a folder with everything in it, if it is there. A link is removed, not followed.
    fn remove_dir_all(&self, path: &Path) -> io::Result<()>;

    /// Sets the executable bits. Does nothing on Windows.
    fn set_executable(&self, path: &Path) -> io::Result<()>;

    /// Sets the mode of a file or a folder, whatever the umask is. Refuses a link. Does nothing on
    /// Windows.
    fn set_mode(&self, path: &Path, mode: SharedMode) -> io::Result<()>;

    /// One line of standard input, or `None` at its end. See [`read_answer`].
    fn read_line(&self) -> io::Result<Option<String>>;

    /// Waits between two tries of a step.
    fn pause(&self, duration: Duration);
}

/// Prints the command line on standard error when `-v` was given.
pub(crate) fn announce(invocation: &Invocation, verbose: bool) {
    if verbose {
        output::write_error(&format!("{}\n", invocation.command_line()));
    }
}

/// Reads to the end and keeps the first `max` bytes, so the writer never blocks.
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

/// Hands each line to `each`, cut at [`MAX_LINE_BYTES`]. Invalid UTF-8 is replaced.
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

fn too_large() -> io::Error {
    io::Error::new(
        io::ErrorKind::FileTooLarge,
        "the file is larger than the tool reads",
    )
}

fn check_read_length(length: usize) -> io::Result<()> {
    match u64::try_from(length) {
        Ok(length) if length <= MAX_READ_BYTES => Ok(()),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a read of more bytes than the tool reads at once",
        )),
    }
}

/// Characters `cmd.exe` gives a meaning in a batch file's arguments, and the line breaks that end
/// its command.
pub(crate) const BATCH_SPECIAL_CHARACTERS: [char; 10] =
    ['%', '"', '^', '&', '|', '<', '>', '!', '\n', '\r'];

/// Whether `text` can be passed to a batch file. `cmd.exe` parses the arguments again, so quoting
/// them does not make these characters safe.
pub(crate) fn is_batch_safe(text: &OsStr) -> bool {
    text.to_str()
        .is_some_and(|text| !text.contains(BATCH_SPECIAL_CHARACTERS))
}

/// Refuses a batch file with an unsafe path or argument. The real port and the fake call this
/// before every run.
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

/// Reads one answer. The part of the line past [`MAX_INPUT_LINE_BYTES`] is dropped, so it does not
/// become the next answer. `None` at the end of the input.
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
        drop_rest_of_line(input)?;
    }
    let text = String::from_utf8_lossy(&kept);
    Ok(Some(text.trim_end_matches(['\n', '\r']).to_owned()))
}
