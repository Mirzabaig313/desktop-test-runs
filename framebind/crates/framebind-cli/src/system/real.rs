//! The real port: the host's own variables, files and processes. The only module of non-test
//! code that reads the host's rules (`std::env::consts::OS`, `cfg(unix)`, `cfg(not(unix))`);
//! every path rule the tool applies itself lives in `tools`, over [`Os`].

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use super::{
    Captured, ErrorTo, Followed, Invocation, MAX_CAPTURE_BYTES, MAX_READ_BYTES, Os, SharedMode,
    Status, System, check_read_length, deadline, follow, read_answer, read_capped, read_lines,
    refuse_unsafe_batch, too_large,
};

/// The machine the tool runs on.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RealSystem;

impl System for RealSystem {
    /// Windows as Windows, macOS as macOS, and every other system by the Linux rules (Unix
    /// paths, `:` in `PATH`, no `.exe`).
    fn os(&self) -> Os {
        match std::env::consts::OS {
            "windows" => Os::Windows,
            "macos" => Os::MacOs,
            _ => Os::Linux,
        }
    }

    fn var(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }

    fn current_dir(&self) -> io::Result<PathBuf> {
        std::env::current_dir()
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_READ_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if u64::try_from(bytes.len()).map_or(true, |length| length > MAX_READ_BYTES) {
            return Err(too_large());
        }
        Ok(bytes)
    }

    fn resolve(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn is_executable(&self, path: &Path) -> bool {
        let Ok(metadata) = path.metadata() else {
            return false;
        };
        metadata.is_file() && has_executable_bit(&metadata)
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<OsString>> {
        let mut names = std::fs::read_dir(path)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        names.sort();
        Ok(names)
    }

    fn run(&self, invocation: &Invocation) -> io::Result<Captured> {
        capture(invocation, Stdio::piped())
    }

    fn capture_output(&self, invocation: &Invocation) -> io::Result<Captured> {
        capture(invocation, Stdio::inherit())
    }

    fn run_lines(
        &self,
        invocation: &Invocation,
        error: ErrorTo,
        each: &mut dyn FnMut(&str),
    ) -> io::Result<Captured> {
        lines(invocation, error, each)
    }

    fn run_lines_within(
        &self,
        invocation: &Invocation,
        limit_ms: Option<u32>,
        each: &mut dyn FnMut(&str),
    ) -> io::Result<Status> {
        refuse_unsafe_batch(invocation)?;
        let limit = limit_ms.map(|limit_ms| Duration::from_millis(limit_ms.into()));
        deadline::run_lines(command(invocation), limit, each)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        Ok(open_file(path)?.metadata()?.len())
    }

    fn read_at(&self, path: &Path, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        check_read_length(length)?;
        let mut file = open_file(path)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = vec![0; length];
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    /// `create_new` as in [`Self::write_new`], so the copy never follows a link at `to`, also
    /// one put there a moment before; `std::fs::copy` would.
    fn copy_file(&self, from: &Path, to: &Path) -> io::Result<()> {
        let mut source = open_file(from)?;
        let length = source.metadata()?.len();
        let mut copy = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(to)
            .map_err(|error| refused_as_taken(to, error))?;
        let copied =
            copy_length(&mut source, &mut copy, length).and_then(|()| copy_mode(&source, &copy));
        drop(copy);
        if copied.is_err() {
            drop(std::fs::remove_file(to));
        }
        copied
    }

    fn start_server(&self, invocation: &Invocation) -> io::Result<Status> {
        refuse_unsafe_batch(invocation)?;
        let mut command = command(invocation);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // On macOS and Linux the standard library closes what a program is not meant to have.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::inherit_handles(&mut command, false);
        let status = command.status()?;
        Ok(Status {
            code: status.code(),
        })
    }

    fn stream(&self, invocation: &Invocation) -> io::Result<Status> {
        refuse_unsafe_batch(invocation)?;
        let mut command = command(invocation);
        if !invocation.reads_input() {
            command.stdin(Stdio::null());
        }
        let status = command.status()?;
        Ok(Status {
            code: status.code(),
        })
    }

    fn follow(&self, app: &Invocation, log: &Invocation) -> io::Result<Followed> {
        follow::follow(app, log)
    }

    fn supervise(&self, tool: &Invocation) -> io::Result<Status> {
        follow::supervise(tool)
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        std::fs::write(path, bytes)
    }

    /// `create_new` opens with `O_CREAT | O_EXCL` on Unix and `CREATE_NEW` on Windows, which
    /// fail on any entry at the path, a link included, so the write never follows one.
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|error| refused_as_taken(path, error))?;
        file.write_all(bytes)?;
        file.flush()
    }

    /// A link at `path` is refused (`InvalidInput`), as the rename would put a file in its
    /// place, and so is a read-only file (`PermissionDenied`), which the rename would replace
    /// with only the folder's write permission. The temporary file is made with `create_new`,
    /// so it is never one already there or a link, takes the old file's permissions, and is
    /// synced before the rename, so the renamed file holds the bytes.
    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let old = std::fs::symlink_metadata(path)?;
        if old.file_type().is_symlink() {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        if old.permissions().readonly() {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let temporary = temporary_beside(path)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        let written = file
            .write_all(bytes)
            .and_then(|()| file.set_permissions(old.permissions()))
            .and_then(|()| file.sync_all());
        drop(file);
        let replaced = written.and_then(|()| std::fs::rename(&temporary, path));
        if replaced.is_err() {
            drop(std::fs::remove_file(&temporary));
        }
        replaced
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    /// `create_new` as in [`Self::write_new`], with the owner-only mode set at creation, so the
    /// file is never readable by others, not even for a moment.
    fn write_private(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        private_mode(&mut options);
        let mut file = options
            .open(path)
            .map_err(|error| refused_as_taken(path, error))?;
        file.write_all(bytes)?;
        file.flush()
    }

    /// `create_dir` fails on anything at the path, so the folder is this run's alone, also when a
    /// run in another container has the same process id.
    fn make_work_folder(&self, path: &Path) -> io::Result<PathBuf> {
        for number in 0..MAX_WORK_FOLDER_TRIES {
            let folder = work_folder_name(path, std::process::id(), number)?;
            match std::fs::create_dir(&folder) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
                Ok(()) => return Ok(folder),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        match std::fs::remove_file(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        match std::fs::remove_dir_all(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    fn set_executable(&self, path: &Path) -> io::Result<()> {
        mark_executable(path)
    }

    fn set_mode(&self, path: &Path, mode: SharedMode) -> io::Result<()> {
        set_mode(path, mode)
    }

    fn read_line(&self) -> io::Result<Option<String>> {
        read_answer(&mut io::stdin().lock())
    }

    fn pause(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Runs `invocation` with no standard input and a piped standard output; standard error is
/// piped (`run`) or the terminal's (`capture_output`). When reading the pipes fails, the child
/// is killed and waited for, so no tool outlives the run that started it.
fn capture(invocation: &Invocation, error: Stdio) -> io::Result<Captured> {
    refuse_unsafe_batch(invocation)?;
    let mut child = command(invocation)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(error)
        .spawn()?;
    let (output, error) = match drain(&mut child) {
        Ok(drained) => drained,
        Err(failure) => {
            // The read's error is the one to report; a child that already ended makes kill
            // fail, and the wait only reaps it.
            drop(child.kill());
            drop(child.wait());
            return Err(failure);
        }
    };
    let status = child.wait()?;
    Ok(Captured {
        status: Status {
            code: status.code(),
        },
        output,
        error,
    })
}

/// Runs `invocation` with no standard input, hands each line of its standard output to `each`
/// as it is read and keeps its standard error or leaves it on the terminal. When reading fails,
/// the child is killed and waited for, as in [`capture`].
fn lines(
    invocation: &Invocation,
    error: ErrorTo,
    each: &mut dyn FnMut(&str),
) -> io::Result<Captured> {
    refuse_unsafe_batch(invocation)?;
    let mut child = command(invocation)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(match error {
            ErrorTo::Kept => Stdio::piped(),
            ErrorTo::Terminal => Stdio::inherit(),
        })
        .spawn()?;
    let output = child.stdout.take();
    let error_pipe = child.stderr.take();
    let read = std::thread::scope(|scope| {
        let error_reader = scope.spawn(move || read_pipe(error_pipe));
        let lines = match output {
            Some(pipe) => read_lines(&mut BufReader::new(pipe), each),
            None => Ok(()),
        };
        let kept = error_reader
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the standard error reader stopped")));
        lines.and(kept)
    });
    let kept = match read {
        Ok(kept) => kept,
        Err(failure) => {
            drop(child.kill());
            drop(child.wait());
            return Err(failure);
        }
    };
    let status = child.wait()?;
    Ok(Captured {
        status: Status {
            code: status.code(),
        },
        output: Vec::new(),
        error: kept,
    })
}

pub(super) fn command(invocation: &Invocation) -> Command {
    let mut command = Command::new(invocation.program());
    command
        .args(invocation.arguments())
        .current_dir(invocation.folder());
    for name in invocation.variables_removed() {
        command.env_remove(name);
    }
    for (name, value) in invocation.variables_set() {
        command.env(name, value);
    }
    command
}

/// Reads the child's standard output and error at the same time, each on its own thread, so
/// neither pipe fills while the other is read.
fn drain(child: &mut Child) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let output = child.stdout.take();
    let error = child.stderr.take();
    std::thread::scope(|scope| {
        let error_reader = scope.spawn(move || read_pipe(error));
        let output = read_pipe(output);
        let error = error_reader
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the standard error reader stopped")));
        Ok((output?, error?))
    })
}

fn read_pipe(pipe: Option<impl Read>) -> io::Result<Vec<u8>> {
    match pipe {
        Some(mut pipe) => read_capped(&mut pipe, MAX_CAPTURE_BYTES),
        None => Ok(Vec::new()),
    }
}

/// Opens the file at `path` to read, once: the kind is read from the opened file, so nothing put
/// at the path in between is taken for it. A link is refused and a named pipe is not waited for
/// ([`OPEN_FLAGS`]); anything but a file is `InvalidInput`.
fn open_file(path: &Path) -> io::Result<File> {
    let opened = open_as_is(path);
    let is_file = match &opened {
        Ok(file) => file.metadata()?.is_file(),
        // A link, and on Windows a folder, fail to open, each with an error of its own.
        Err(_) => std::fs::symlink_metadata(path).map_or(true, |found| found.is_file()),
    };
    if is_file {
        return opened;
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "the path names no file",
    ))
}

/// `O_NOFOLLOW | O_NONBLOCK`: opening a link fails, and opening a named pipe returns at once. The
/// numbers are the system's, which the standard library does not name; the tests that open a link
/// and a pipe hold them. The second flag stays set, as clearing it needs `fcntl`, which the
/// standard library does not offer and this crate, which forbids `unsafe`, cannot call; it changes
/// nothing for the reads of a file, and anything else is closed unread.
#[cfg(target_os = "macos")]
const OPEN_FLAGS: i32 = 0x0100 | 0x0004;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const OPEN_FLAGS: i32 = 0o400_000 | 0o4_000;
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const OPEN_FLAGS: i32 = 0o100_000 | 0o4_000;

#[cfg(any(
    target_os = "macos",
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
))]
fn open_as_is(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .custom_flags(OPEN_FLAGS)
        .open(path)
}

/// `FILE_FLAG_OPEN_REPARSE_POINT`: a link is opened itself, and its kind is no file.
#[cfg(windows)]
fn open_as_is(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .custom_flags(0x0020_0000)
        .open(path)
}

/// On a system whose flags are not known here the path is looked at first, so something put there
/// between the look and the open is followed or waited for.
#[cfg(not(any(
    windows,
    target_os = "macos",
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
fn open_as_is(path: &Path) -> io::Result<File> {
    if !std::fs::symlink_metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    File::open(path)
}

/// `error`, the refusal of a new file at `path`, as the port reports it: `AlreadyExists` when
/// something is there. Windows answers `PermissionDenied` for a folder in the file's place, and
/// Unix answers `AlreadyExists` by itself. It only names the refusal, which has already happened.
pub(super) fn refused_as_taken(path: &Path, error: io::Error) -> io::Error {
    let denied = error.kind() == io::ErrorKind::PermissionDenied;
    if denied && std::fs::symlink_metadata(path).is_ok() {
        return io::ErrorKind::AlreadyExists.into();
    }
    error
}

/// Copies `source`, which held `length` bytes when it was opened, to `copy`: never more than
/// that, and a source that ends sooner or goes on after it is `InvalidData`.
pub(super) fn copy_length(
    source: &mut impl Read,
    copy: &mut impl Write,
    length: u64,
) -> io::Result<()> {
    let copied = io::copy(&mut source.by_ref().take(length), copy)?;
    let further = io::copy(&mut source.by_ref().take(1), &mut io::sink())?;
    if copied == length && further == 0 {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "the file changed while it was copied",
    ))
}

/// The most names tried for a run's own folder: each one taken is what a stopped run left.
const MAX_WORK_FOLDER_TRIES: u32 = 100;

/// `.<name>.<process id>-<number>.framebind-tmp` beside `path`.
pub(super) fn work_folder_name(path: &Path, process: u32, number: u32) -> io::Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut hidden = OsString::from(".");
    hidden.push(name);
    hidden.push(format!(".{process}-{number}.framebind-tmp"));
    Ok(path.with_file_name(hidden))
}

/// `.<name>.<process id>.framebind-tmp` beside `path`: hidden, in the same folder (a rename
/// stays on one file system), and the process id keeps two runs apart.
fn temporary_beside(path: &Path) -> io::Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut temporary = OsString::from(".");
    temporary.push(name);
    temporary.push(format!(".{}.framebind-tmp", std::process::id()));
    Ok(path.with_file_name(temporary))
}

#[cfg(unix)]
fn has_executable_bit(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

/// Windows has no executable bit: a file that exists runs.
#[cfg(not(unix))]
fn has_executable_bit(_metadata: &std::fs::Metadata) -> bool {
    true
}

/// Gives `copy` the read, write and execute bits of `source`, and no set-user or set-group bit.
#[cfg(unix)]
fn copy_mode(source: &File, copy: &File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = source.metadata()?.permissions().mode() & 0o777;
    copy.set_permissions(std::fs::Permissions::from_mode(mode))
}

/// Windows has no mode, and a read-only source must not make a copy the next build cannot clear.
#[cfg(not(unix))]
fn copy_mode(_source: &File, _copy: &File) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn mark_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = path.metadata()?.permissions();
    permissions.set_mode(permissions.mode() | 0o111);
    std::fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
fn mark_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// The mode is set on what was opened, and [`open_as_is`] opens no link, so nothing put at the path
/// in between gets it.
#[cfg(unix)]
fn set_mode(path: &Path, mode: SharedMode) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let bits = match mode {
        SharedMode::Runs => 0o755,
        SharedMode::Reads => 0o644,
    };
    open_as_is(path)?.set_permissions(std::fs::Permissions::from_mode(bits))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: SharedMode) -> io::Result<()> {
    Ok(())
}

/// Sets the owner-only mode of a new file on Unix; Windows has no such mode and leaves the file
/// in its folder's rights.
#[cfg(unix)]
fn private_mode(options: &mut OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(0o600);
}

#[cfg(not(unix))]
fn private_mode(_options: &mut OpenOptions) {}
