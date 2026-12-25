//! The real port: the host's own variables, files and processes. The only module of non-test
//! code that reads the host's rules (`std::env::consts::OS`, `cfg(unix)`, `cfg(not(unix))`);
//! every path rule the tool applies itself lives in `tools`, over [`Os`].

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use super::{
    Captured, ErrorTo, Followed, Invocation, MAX_CAPTURE_BYTES, MAX_READ_BYTES, Os, Status, System,
    follow, read_answer, read_capped, read_lines, refuse_unsafe_batch, too_large,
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
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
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
        let mut file = options.open(path)?;
        file.write_all(bytes)?;
        file.flush()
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

/// Sets the owner-only mode of a new file on Unix; Windows has no such mode and leaves the file
/// in its folder's rights.
#[cfg(unix)]
fn private_mode(options: &mut OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(0o600);
}

#[cfg(not(unix))]
fn private_mode(_options: &mut OpenOptions) {}
