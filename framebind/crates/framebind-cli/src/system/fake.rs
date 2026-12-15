//! The fake system every unit test runs on, the crate's one copy: an in-memory file tree, a
//! table of tool answers keyed by program and arguments, recorded invocations with the way each
//! ran, variables and queued standard input, all under an [`Os`] the test picks. It refuses an
//! unsafe batch-file run as the real port does.
//!
//! The files are keyed by `PathBuf`, so a Windows path (`C:\Users\me`) is a key on any machine
//! as long as the test builds it with the same `Path::join` as the code under test. Parents are
//! the `Path::parent` of each key, so a test that walks up folders uses Unix forms.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{
    Captured, Invocation, MAX_READ_BYTES, Os, Status, System, read_answer, refuse_unsafe_batch,
    too_large,
};

/// How a recorded invocation ran: which method of the port started it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunMode {
    /// [`System::run`]: both outputs captured.
    Captured,
    /// [`System::capture_output`]: standard output captured, standard error on the terminal.
    OutputCaptured,
    /// [`System::stream`]: both on the terminal.
    Streamed,
}

/// A run's program and arguments, the key of the answer table.
type AnswerKey = (PathBuf, Vec<OsString>);

#[derive(Debug, Clone)]
struct FakeFile {
    bytes: Vec<u8>,
    executable: bool,
}

/// The fake system. Setters take `&mut self` and return it for chaining; the port's methods
/// take `&self` and keep their changes behind `RefCell`s.
#[derive(Debug)]
pub(crate) struct FakeSystem {
    os: Os,
    variables: HashMap<String, OsString>,
    current_folder: PathBuf,
    files: RefCell<BTreeMap<PathBuf, FakeFile>>,
    folders: RefCell<BTreeSet<PathBuf>>,
    answers: RefCell<HashMap<AnswerKey, VecDeque<Captured>>>,
    invocations: RefCell<Vec<(RunMode, Invocation)>>,
    /// The number of files at the start of each recorded invocation, in the same order.
    files_at_runs: RefCell<Vec<usize>>,
    /// Folders whose listing fails, as a folder the user cannot read.
    unlistable: BTreeSet<PathBuf>,
    /// Entries that do not exist to [`System::exists`] but block a folder or file made there,
    /// as a link that points nowhere does.
    dangling: BTreeSet<PathBuf>,
    input: RefCell<VecDeque<u8>>,
}

impl FakeSystem {
    /// An empty machine on `os`, in its root folder, with no variables, files or tools.
    pub(crate) fn new(os: Os) -> Self {
        let root = if os == Os::Windows { r"C:\" } else { "/" };
        Self {
            os,
            variables: HashMap::new(),
            current_folder: PathBuf::from(root),
            files: RefCell::default(),
            folders: RefCell::default(),
            answers: RefCell::default(),
            invocations: RefCell::default(),
            files_at_runs: RefCell::default(),
            unlistable: BTreeSet::new(),
            dangling: BTreeSet::new(),
            input: RefCell::default(),
        }
    }

    /// Sets environment variable `name`.
    pub(crate) fn variable(&mut self, name: &str, value: &str) -> &mut Self {
        self.variables.insert(name.to_owned(), value.into());
        self
    }

    /// Sets the folder the tool was started in.
    pub(crate) fn current_folder(&mut self, path: &str) -> &mut Self {
        self.current_folder = PathBuf::from(path);
        self
    }

    /// Writes a file that does not run, with its parent folders.
    pub(crate) fn file(&mut self, path: &Path, bytes: &[u8]) -> &mut Self {
        self.put(path, bytes.to_vec(), false);
        self
    }

    /// Writes an empty file with the executable bit, with its parent folders.
    pub(crate) fn executable(&mut self, path: &Path) -> &mut Self {
        self.put(path, Vec::new(), true);
        self
    }

    /// Creates a folder and its parents.
    pub(crate) fn folder(&mut self, path: &Path) -> &mut Self {
        self.add_folders(path);
        self
    }

    /// Queues `captured` as an answer to a run of `program` with exactly `arguments`; a stream
    /// of it ends with `captured`'s status. Runs take the queued answers in order, and the last
    /// one answers every later run, so a check run twice (after `doctor --fix`) can see a
    /// second answer.
    pub(crate) fn answer(
        &mut self,
        program: &str,
        arguments: &[&str],
        captured: Captured,
    ) -> &mut Self {
        let key = (
            PathBuf::from(program),
            arguments.iter().map(OsString::from).collect(),
        );
        self.answers
            .get_mut()
            .entry(key)
            .or_default()
            .push_back(captured);
        self
    }

    /// Drops every answer queued for `program` with exactly `arguments`, then queues
    /// `captured`, so a test changes one answer of a shared fixture.
    pub(crate) fn replace_answer(
        &mut self,
        program: &str,
        arguments: &[&str],
        captured: Captured,
    ) -> &mut Self {
        let key = (
            PathBuf::from(program),
            arguments.iter().map(OsString::from).collect(),
        );
        self.answers.get_mut().remove(&key);
        self.answer(program, arguments, captured)
    }

    /// Makes the listing of folder `path` fail, as a folder the user cannot read.
    pub(crate) fn unlistable(&mut self, path: &Path) -> &mut Self {
        self.unlistable.insert(path.to_path_buf());
        self
    }

    /// Puts a link that points nowhere at `path`: it does not exist, and making a folder or a
    /// new file there fails.
    pub(crate) fn dangling(&mut self, path: &Path) -> &mut Self {
        self.dangling.insert(path.to_path_buf());
        self
    }

    /// Removes the file at `path`, or the folder at `path` with everything in it, so a test
    /// takes one part away from a shared fixture.
    pub(crate) fn remove(&mut self, path: &Path) -> &mut Self {
        self.files
            .get_mut()
            .retain(|file, _| !file.starts_with(path));
        self.folders
            .get_mut()
            .retain(|folder| !folder.starts_with(path));
        self
    }

    /// Adds `line` and a line feed to standard input, for [`System::read_line`].
    pub(crate) fn input(&mut self, line: &str) -> &mut Self {
        let input = self.input.get_mut();
        input.extend(line.as_bytes());
        input.push_back(b'\n');
        self
    }

    /// Every invocation that started so far, in order.
    pub(crate) fn invocations(&self) -> Vec<Invocation> {
        self.recorded()
            .into_iter()
            .map(|(_, invocation)| invocation)
            .collect()
    }

    /// Every invocation that started so far, in order, with the way it ran.
    pub(crate) fn recorded(&self) -> Vec<(RunMode, Invocation)> {
        self.invocations.borrow().clone()
    }

    /// How many files the machine held as each recorded invocation started, in order, so a
    /// test sees what a command wrote before it ran a tool.
    pub(crate) fn files_at_runs(&self) -> Vec<usize> {
        self.files_at_runs.borrow().clone()
    }

    /// The path of every file, sorted.
    pub(crate) fn file_paths(&self) -> Vec<PathBuf> {
        self.files.borrow().keys().cloned().collect()
    }

    fn put(&self, path: &Path, bytes: Vec<u8>, executable: bool) {
        if let Some(parent) = path.parent() {
            self.add_folders(parent);
        }
        self.files
            .borrow_mut()
            .insert(path.to_path_buf(), FakeFile { bytes, executable });
    }

    fn add_folders(&self, path: &Path) {
        let mut folders = self.folders.borrow_mut();
        for folder in path.ancestors() {
            if !folder.as_os_str().is_empty() {
                folders.insert(folder.to_path_buf());
            }
        }
    }

    /// The answer to `invocation`, recorded with `mode`; a refused batch-file run is not
    /// recorded, as it never starts.
    fn answer_for(&self, invocation: &Invocation, mode: RunMode) -> io::Result<Captured> {
        refuse_unsafe_batch(invocation)?;
        self.invocations
            .borrow_mut()
            .push((mode, invocation.clone()));
        self.files_at_runs
            .borrow_mut()
            .push(self.files.borrow().len());
        let key = (
            invocation.program().to_path_buf(),
            invocation.arguments().to_vec(),
        );
        let mut answers = self.answers.borrow_mut();
        let queued = answers.get_mut(&key).filter(|queued| !queued.is_empty());
        match queued {
            Some(queued) if queued.len() > 1 => Ok(queued.pop_front().expect("checked above")),
            Some(queued) => Ok(queued[0].clone()),
            None => panic!(
                "unexpected invocation: {} {:?}",
                invocation.program().display(),
                invocation.arguments()
            ),
        }
    }
}

impl System for FakeSystem {
    fn os(&self) -> Os {
        self.os
    }

    /// Windows reads variable names without regard to case, as its environment does.
    fn var(&self, name: &str) -> Option<OsString> {
        if self.os == Os::Windows {
            return self
                .variables
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.clone());
        }
        self.variables.get(name).cloned()
    }

    fn current_dir(&self) -> io::Result<PathBuf> {
        Ok(self.current_folder.clone())
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let files = self.files.borrow();
        let file = files
            .get(path)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        if u64::try_from(file.bytes.len()).map_or(true, |length| length > MAX_READ_BYTES) {
            return Err(too_large());
        }
        Ok(file.bytes.clone())
    }

    fn exists(&self, path: &Path) -> bool {
        self.files.borrow().contains_key(path) || self.folders.borrow().contains(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.files.borrow().contains_key(path)
    }

    fn is_executable(&self, path: &Path) -> bool {
        self.files
            .borrow()
            .get(path)
            .is_some_and(|file| self.os == Os::Windows || file.executable)
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<OsString>> {
        if self.unlistable.contains(path) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        if !self.folders.borrow().contains(path) {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        let files = self.files.borrow();
        let folders = self.folders.borrow();
        let names: BTreeSet<OsString> = files
            .keys()
            .chain(folders.iter())
            .filter(|child| child.parent() == Some(path))
            .filter_map(|child| child.file_name().map(OsString::from))
            .collect();
        Ok(names.into_iter().collect())
    }

    fn run(&self, invocation: &Invocation) -> io::Result<Captured> {
        self.answer_for(invocation, RunMode::Captured)
    }

    /// The answer's standard error is dropped: on a real terminal the developer sees it, and a
    /// test prints nothing.
    fn capture_output(&self, invocation: &Invocation) -> io::Result<Captured> {
        let mut captured = self.answer_for(invocation, RunMode::OutputCaptured)?;
        captured.error.clear();
        Ok(captured)
    }

    fn stream(&self, invocation: &Invocation) -> io::Result<Status> {
        Ok(self.answer_for(invocation, RunMode::Streamed)?.status)
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.put(path, bytes.to_vec(), false);
        Ok(())
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.exists(path) || self.dangling.contains(path) {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        self.put(path, bytes.to_vec(), false);
        Ok(())
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        if path
            .ancestors()
            .any(|folder| self.dangling.contains(folder))
        {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        self.add_folders(path);
        Ok(())
    }

    fn set_executable(&self, path: &Path) -> io::Result<()> {
        if self.os == Os::Windows {
            return Ok(());
        }
        let mut files = self.files.borrow_mut();
        let file = files
            .get_mut(path)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        file.executable = true;
        Ok(())
    }

    fn read_line(&self) -> io::Result<Option<String>> {
        read_answer(&mut *self.input.borrow_mut())
    }
}

impl Captured {
    /// A run that exited with `code` after printing `output` and `error`.
    pub(crate) fn exited(code: i32, output: &str, error: &str) -> Self {
        Self {
            status: Status { code: Some(code) },
            output: output.as_bytes().to_vec(),
            error: error.as_bytes().to_vec(),
        }
    }
}

/// A folder of its own under the system's temporary folder, removed with everything in it when
/// the guard drops, for the tests of the real port.
#[derive(Debug)]
pub(crate) struct TempFolder {
    path: PathBuf,
}

impl TempFolder {
    /// Creates `<temp>/framebind-cli-<name>-<process>-<count>`.
    pub(crate) fn new(name: &str) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "framebind-cli-{name}-{}-{count}",
            std::process::id()
        ));
        if let Err(error) = std::fs::create_dir_all(&path) {
            panic!("{}: cannot be created: {error}", path.display());
        }
        Self { path }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.path));
    }
}

/// An argument that is not UTF-8, built the one way each OS allows.
pub(crate) fn non_utf8_argument() -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(vec![b'a', 0xff])
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        OsString::from_wide(&[u16::from(b'a'), 0xD800])
    }
}
