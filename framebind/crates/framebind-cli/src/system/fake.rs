//! The fake system every unit test runs on, the crate's one copy: an in-memory file tree, a
//! table of tool answers keyed by program and arguments, recorded invocations with the way each
//! ran, variables and queued standard input, all under an [`Os`] the test picks. It refuses an
//! unsafe batch-file run as the real port does.
//!
//! The files are keyed by `PathBuf`, so a Windows path (`C:\Users\me`) is a key on any machine
//! as long as the test builds it with the same `Path::join` as the code under test. Parents are
//! the `Path::parent` of each key, so a test that walks up folders uses Unix forms.
//!
//! `Path::join` writes the separator of the machine the tests run on, so on Windows a run of a
//! fake Mac would hold `/work\hello`. The fake matches and records each run of a fake Mac or
//! Linux machine with that machine's `/` in its program, arguments and folder
//! ([`FakeSystem::on_this_machine`]), so one expected text holds on every machine. Nothing else
//! is rewritten: a run's variables and the bytes of every written file are kept as the code under
//! test made them.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::{
    Captured, ErrorTo, FirstEnd, Followed, Invocation, MAX_READ_BYTES, Os, SharedMode, Status,
    System, check_read_length, read_answer, refuse_unsafe_batch, too_large,
};

use super::real::work_folder_name;

/// The most links [`System::resolve`] follows in the fake before it gives up.
const MAX_FAKE_LINK_STEPS: usize = 40;

/// How a recorded invocation ran: which method of the port started it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunMode {
    /// [`System::run`]: both outputs captured.
    Captured,
    /// [`System::capture_output`]: standard output captured, standard error on the terminal.
    OutputCaptured,
    /// [`System::start_server`]: nothing captured, and nothing of the tool's handed over.
    Server,
    /// [`System::stream`]: both on the terminal.
    Streamed,
    /// [`System::run_lines`]: standard output read line by line.
    Lines,
    /// [`System::run_lines_within`]: both outputs read line by line, for at most this many
    /// milliseconds, or with no limit.
    LinesWithin(Option<u32>),
    /// [`System::follow`]: run beside another tool until one of the two ends.
    Followed,
    /// [`System::supervise`]: one tool on the terminal under the guard.
    Supervised,
}

/// A run's program and arguments, the key of the answer table.
type AnswerKey = (PathBuf, Vec<OsString>);

#[derive(Debug, Clone)]
struct FakeFile {
    bytes: Vec<u8>,
    executable: bool,
}

/// A watched file as an invocation started: its bytes and whether it was private; none when it
/// was not there.
pub(crate) type Noted = Option<(Vec<u8>, bool)>;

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
    /// Links, from the path where each sits to its target, which [`System::resolve`] follows.
    links: BTreeMap<PathBuf, PathBuf>,
    /// Whether [`System::current_dir`] fails, as a folder removed after the tool started.
    current_folder_unreadable: bool,
    /// Files whose [`System::replace`] fails, as a file the user cannot write.
    unreplaceable: BTreeSet<PathBuf>,
    /// The durations asked of [`System::pause`], in order.
    pauses: RefCell<Vec<Duration>>,
    /// Files a tool leaves when it runs with exactly these arguments, as `actool` leaves
    /// `Assets.car`: written each time the run is answered.
    effects: HashMap<AnswerKey, Vec<(PathBuf, Vec<u8>)>>,
    /// The files made with [`System::write_private`].
    private: RefCell<BTreeSet<PathBuf>>,
    /// Every path [`System::read`] was asked for, in order.
    reads: RefCell<Vec<PathBuf>>,
    /// Files whose bytes and privacy are noted as each invocation starts.
    watched: Vec<PathBuf>,
    snapshots: RefCell<Vec<Vec<Noted>>>,
    /// Runs that never end by themselves, which [`System::run_lines_within`] stops.
    endless: BTreeSet<AnswerKey>,
    /// Files of other runs, each with the folder whose moving away makes it appear.
    rivals: RefCell<VecDeque<(PathBuf, PathBuf)>>,
    /// The modes given with [`System::set_mode`].
    modes: RefCell<BTreeMap<PathBuf, SharedMode>>,
    /// Files and folders in use, each with how often a rename of it is still refused, and Windows'
    /// number of the refusal; none for `PermissionDenied`.
    busy: RefCell<BTreeMap<PathBuf, (u32, Option<i32>)>>,
    /// Folders that stay when they are removed, as one with a program that runs.
    undeletable: BTreeSet<PathBuf>,
    /// Whether a rename to a folder that is there is `PermissionDenied`, as on Windows.
    denies_taken_places: bool,
    /// Every rename that was done, in order.
    renames: RefCell<Vec<(PathBuf, PathBuf)>>,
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
            links: BTreeMap::new(),
            current_folder_unreadable: false,
            unreplaceable: BTreeSet::new(),
            pauses: RefCell::default(),
            effects: HashMap::new(),
            private: RefCell::default(),
            reads: RefCell::default(),
            watched: Vec::new(),
            snapshots: RefCell::default(),
            endless: BTreeSet::new(),
            rivals: RefCell::default(),
            modes: RefCell::default(),
            busy: RefCell::default(),
            undeletable: BTreeSet::new(),
            denies_taken_places: false,
            renames: RefCell::default(),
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

    /// Whether file `path` has the executable bit itself, which [`System::set_executable`] sets
    /// on macOS and Linux and leaves alone on Windows. [`System::is_executable`] cannot tell:
    /// on Windows it answers true for every file.
    pub(crate) fn has_executable_bit(&self, path: &Path) -> bool {
        self.files
            .borrow()
            .get(path)
            .is_some_and(|file| file.executable)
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
        let key = self.answer_key(program, arguments);
        self.answers
            .get_mut()
            .entry(key)
            .or_default()
            .push_back(captured);
        self
    }

    /// Makes every run of `program` with exactly `arguments` leave the file `path` holding
    /// `bytes`, as a tool that writes its output does.
    pub(crate) fn effect(
        &mut self,
        program: &str,
        arguments: &[&str],
        path: &Path,
        bytes: &[u8],
    ) -> &mut Self {
        let key = self.answer_key(program, arguments);
        self.effects
            .entry(key)
            .or_default()
            .push((path.to_path_buf(), bytes.to_vec()));
        self
    }

    /// Makes every run of `program` with exactly `arguments` run on after its answer's lines, so
    /// [`System::run_lines_within`] stops it at its limit; no time passes.
    pub(crate) fn endless(&mut self, program: &str, arguments: &[&str]) -> &mut Self {
        let key = self.answer_key(program, arguments);
        self.endless.insert(key);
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
        let key = self.answer_key(program, arguments);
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

    /// Puts a link at `path` to `target`, which [`System::resolve`] follows. The other methods do
    /// not follow it: a test puts the files it reads at the paths the code reads.
    /// [`System::copy_file`] refuses one at either end, and the ranged reads refuse one too.
    pub(crate) fn link(&mut self, path: &Path, target: &Path) -> &mut Self {
        self.links.insert(path.to_path_buf(), target.to_path_buf());
        self
    }

    /// Makes `file` appear the next time `folder` is renamed away, as another run's folder put in the
    /// same place in between. Several come one after the other.
    pub(crate) fn rival(&mut self, folder: &Path, file: &Path) -> &mut Self {
        let rival = (folder.to_path_buf(), file.to_path_buf());
        self.rivals.get_mut().push_back(rival);
        self
    }

    /// Refuses the next `times` renames of `folder`, as Windows does while a program in it runs.
    pub(crate) fn busy(&mut self, folder: &Path, times: u32) -> &mut Self {
        let refusal = (times, None);
        self.busy.get_mut().insert(folder.to_path_buf(), refusal);
        self
    }

    /// Refuses the next `times` renames of `path` with Windows' error `number`, which the standard
    /// library may have no kind for.
    pub(crate) fn locked(&mut self, path: &Path, times: u32, number: i32) -> &mut Self {
        let refusal = (times, Some(number));
        self.busy.get_mut().insert(path.to_path_buf(), refusal);
        self
    }

    /// Makes [`System::remove_dir_all`] of `folder` fail and leave it as it is.
    pub(crate) fn undeletable(&mut self, folder: &Path) -> &mut Self {
        self.undeletable.insert(folder.to_path_buf());
        self
    }

    /// Makes a rename to a folder that is there `PermissionDenied`, as on Windows.
    pub(crate) fn denies_taken_places(&mut self) -> &mut Self {
        self.denies_taken_places = true;
        self
    }

    /// Every rename done so far, in order.
    pub(crate) fn renames(&self) -> Vec<(PathBuf, PathBuf)> {
        self.renames.borrow().clone()
    }

    /// Takes away the link at `path`.
    pub(crate) fn unlink(&mut self, path: &Path) -> &mut Self {
        self.links.remove(path);
        self
    }

    /// Makes [`System::current_dir`] fail.
    pub(crate) fn current_folder_unreadable(&mut self) -> &mut Self {
        self.current_folder_unreadable = true;
        self
    }

    /// Makes [`System::replace`] of `path` fail and leave the file as it is.
    pub(crate) fn refuse_replace(&mut self, path: &Path) -> &mut Self {
        self.unreplaceable.insert(path.to_path_buf());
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

    /// Whether the file at `path` was made with [`System::write_private`].
    pub(crate) fn is_private(&self, path: &Path) -> bool {
        self.private.borrow().contains(path)
    }

    /// The mode [`System::set_mode`] gave `path`, if it did.
    pub(crate) fn mode(&self, path: &Path) -> Option<SharedMode> {
        self.modes.borrow().get(path).copied()
    }

    /// Notes the bytes of `path` and whether it is private as each invocation starts, so a test
    /// sees a file a tool is given before the command that made it goes away.
    pub(crate) fn watch(&mut self, path: &Path) -> &mut Self {
        self.watched.push(path.to_path_buf());
        self
    }

    /// For each invocation so far, in order, what each watched file held when it started: its
    /// bytes and whether it was private, or none when it was not there.
    pub(crate) fn watched_at_runs(&self) -> Vec<Vec<Noted>> {
        self.snapshots.borrow().clone()
    }

    /// Every path [`System::read`] was asked for so far, in order.
    pub(crate) fn reads(&self) -> Vec<PathBuf> {
        self.reads.borrow().clone()
    }

    /// Every pause asked for so far, in order; none of them waited.
    pub(crate) fn pauses(&self) -> Vec<Duration> {
        self.pauses.borrow().clone()
    }

    /// The path of every file, sorted.
    pub(crate) fn file_paths(&self) -> Vec<PathBuf> {
        self.files.borrow().keys().cloned().collect()
    }

    /// The key of a run of `program` with `arguments` as a test names them.
    fn answer_key(&self, program: &str, arguments: &[&str]) -> AnswerKey {
        let run = self.on_this_machine(&Invocation::new(program, "").args(arguments));
        (run.program, run.arguments)
    }

    /// `invocation` with the separators of the fake machine: its program, arguments and folder
    /// written with `/` when the machine is a Mac or Linux and the tests run on Windows, and
    /// `invocation` itself otherwise.
    fn on_this_machine(&self, invocation: &Invocation) -> Invocation {
        let mut run = invocation.clone();
        if self.os != Os::Windows {
            run.program = with_slashes(run.program.as_os_str(), MAIN_SEPARATOR).into();
            run.folder = with_slashes(run.folder.as_os_str(), MAIN_SEPARATOR).into();
            for argument in &mut run.arguments {
                *argument = with_slashes(argument, MAIN_SEPARATOR);
            }
        }
        run
    }

    /// The file at `path`; a folder or a link there is `InvalidInput`, and nothing is `NotFound`.
    fn file_at(&self, path: &Path) -> io::Result<FakeFile> {
        let is_link = self.links.contains_key(path) || self.dangling.contains(path);
        if is_link || self.folders.borrow().contains(path) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let files = self.files.borrow();
        let file = files.get(path).ok_or(io::ErrorKind::NotFound)?;
        Ok(file.clone())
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
        let run = self.on_this_machine(invocation);
        self.invocations.borrow_mut().push((mode, run.clone()));
        self.files_at_runs
            .borrow_mut()
            .push(self.files.borrow().len());
        let noted = self
            .watched
            .iter()
            .map(|path| {
                let files = self.files.borrow();
                files
                    .get(path)
                    .map(|file| (file.bytes.clone(), self.private.borrow().contains(path)))
            })
            .collect();
        self.snapshots.borrow_mut().push(noted);
        let key = (run.program, run.arguments);
        for (path, bytes) in self.effects.get(&key).into_iter().flatten() {
            self.put(path, bytes.clone(), false);
        }
        let mut answers = self.answers.borrow_mut();
        let queued = answers.get_mut(&key).filter(|queued| !queued.is_empty());
        match queued {
            Some(queued) if queued.len() > 1 => Ok(queued.pop_front().expect("checked above")),
            Some(queued) => Ok(queued[0].clone()),
            None => panic!("unexpected invocation: {} {:?}", key.0.display(), key.1),
        }
    }
}

/// `text` with the separators `Path::join` writes on the machine the tests run on written as
/// `/`, for a test that compares a printed or listed path with one text on every machine. The
/// bytes of a written file are never read through it: they are compared as they are.
pub(crate) fn in_unix_form(text: &str) -> String {
    text.replace(MAIN_SEPARATOR, "/")
}

/// `text` with each `separator` written as `/`; a text that is not UTF-8 is kept as it is.
pub(super) fn with_slashes(text: &OsStr, separator: char) -> OsString {
    text.to_str().map_or_else(
        || text.to_owned(),
        |text| text.replace(separator, "/").into(),
    )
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
        if self.current_folder_unreadable {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        Ok(self.current_folder.clone())
    }

    /// Follows the links whose path starts `path`, at most [`MAX_FAKE_LINK_STEPS`] times, as a
    /// real system refuses a loop; the result must exist.
    fn resolve(&self, path: &Path) -> io::Result<PathBuf> {
        let mut resolved = path.to_path_buf();
        for _ in 0..MAX_FAKE_LINK_STEPS {
            let Some((from, to)) = self
                .links
                .iter()
                .find(|(from, _)| resolved.starts_with(from))
            else {
                break;
            };
            let rest = resolved
                .strip_prefix(from)
                .expect("checked above")
                .to_path_buf();
            resolved = to.join(rest);
        }
        // `join` of an empty rest leaves a trailing separator; the components drop it.
        let mut resolved: PathBuf = resolved.components().collect();
        if self.os != Os::Windows && cfg!(windows) {
            // Tests of the Mac's and Linux's paths run on Windows too, which joins with its own
            // separator.
            resolved = PathBuf::from(resolved.to_string_lossy().replace('\\', "/"));
        }
        if self.exists(&resolved) {
            Ok(resolved)
        } else {
            Err(io::Error::from(io::ErrorKind::NotFound))
        }
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.reads.borrow_mut().push(path.to_path_buf());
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

    /// The answer's standard output goes line by line to `each`; its standard error is kept or
    /// dropped as the real port does.
    fn run_lines(
        &self,
        invocation: &Invocation,
        error: ErrorTo,
        each: &mut dyn FnMut(&str),
    ) -> io::Result<Captured> {
        let mut captured = self.answer_for(invocation, RunMode::Lines)?;
        for line in captured.output_lines() {
            each(&line);
        }
        captured.output.clear();
        if error == ErrorTo::Terminal {
            captured.error.clear();
        }
        Ok(captured)
    }

    /// The answer's standard output goes line by line to `each`, then its standard error.
    fn run_lines_within(
        &self,
        invocation: &Invocation,
        limit_ms: Option<u32>,
        each: &mut dyn FnMut(&str),
    ) -> io::Result<Status> {
        let captured = self.answer_for(invocation, RunMode::LinesWithin(limit_ms))?;
        for line in captured
            .output_lines()
            .iter()
            .chain(&captured.error_lines())
        {
            each(line);
        }
        let run = self.on_this_machine(invocation);
        if self.endless.contains(&(run.program, run.arguments)) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(captured.status)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        let file = self.file_at(path)?;
        Ok(u64::try_from(file.bytes.len()).expect("a test's file fits"))
    }

    fn read_at(&self, path: &Path, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        check_read_length(length)?;
        let file = self.file_at(path)?;
        usize::try_from(offset)
            .ok()
            .and_then(|start| file.bytes.get(start..start.checked_add(length)?))
            .map(<[u8]>::to_vec)
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }

    /// The folder of `to` must exist, as on a real machine.
    fn copy_file(&self, from: &Path, to: &Path) -> io::Result<()> {
        let file = self.file_at(from)?;
        if self.exists(to) || self.dangling.contains(to) || self.links.contains_key(to) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if !to.parent().is_some_and(|folder| self.exists(folder)) {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.put(to, file.bytes, file.executable);
        Ok(())
    }

    /// A server with no answer prepared starts.
    fn start_server(&self, invocation: &Invocation) -> io::Result<Status> {
        let run = self.on_this_machine(invocation);
        self.answers
            .borrow_mut()
            .entry((run.program, run.arguments))
            .or_insert_with(|| VecDeque::from([Captured::exited(0, "", "")]));
        Ok(self.answer_for(invocation, RunMode::Server)?.status)
    }

    fn stream(&self, invocation: &Invocation) -> io::Result<Status> {
        Ok(self.answer_for(invocation, RunMode::Streamed)?.status)
    }

    /// Records the log, then the app, as [`RunMode::Followed`] and answers each with its
    /// queued answer's status. The app ends first unless the log's answer is a failure, which
    /// stands for a log that stopped before the app did; the tool that did not end first has
    /// its status as answered (a real one was stopped by a signal, which the answer cannot
    /// tell).
    fn follow(&self, app: &Invocation, log: &Invocation) -> io::Result<Followed> {
        let log_status = self.answer_for(log, RunMode::Followed)?.status;
        let app_status = self.answer_for(app, RunMode::Followed)?.status;
        let first = if log_status.succeeded() {
            FirstEnd::App
        } else {
            FirstEnd::Log
        };
        Ok(Followed {
            first,
            app: app_status,
            log: log_status,
        })
    }

    fn supervise(&self, tool: &Invocation) -> io::Result<Status> {
        Ok(self.answer_for(tool, RunMode::Supervised)?.status)
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.put(path, bytes.to_vec(), false);
        Ok(())
    }

    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.unreplaceable.contains(path) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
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

    fn write_private(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.write_new(path, bytes)?;
        self.private.borrow_mut().insert(path.to_path_buf());
        Ok(())
    }

    /// The first run's folder of process 1.
    fn make_work_folder(&self, path: &Path) -> io::Result<PathBuf> {
        let folder = work_folder_name(path, 1, 0)?;
        if self.exists(&folder) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if !path.parent().is_some_and(|parent| self.exists(parent)) {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.add_folders(&folder);
        Ok(folder)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if !self.exists(from) {
            return Err(io::ErrorKind::NotFound.into());
        }
        if let Some((left @ 1.., number)) = self.busy.borrow_mut().get_mut(from) {
            *left -= 1;
            return Err(number.map_or_else(
                || io::ErrorKind::PermissionDenied.into(),
                io::Error::from_raw_os_error,
            ));
        }
        if self.folders.borrow().contains(to) {
            let taken = if self.denies_taken_places {
                io::ErrorKind::PermissionDenied
            } else {
                io::ErrorKind::DirectoryNotEmpty
            };
            return Err(taken.into());
        }
        self.files.borrow_mut().remove(to);
        let done = (from.to_path_buf(), to.to_path_buf());
        self.renames.borrow_mut().push(done);
        let moved = |path: &Path| {
            let rest = path.strip_prefix(from).ok()?;
            // `join` of an empty rest leaves a trailing separator; the components drop it.
            Some(to.join(rest).components().collect::<PathBuf>())
        };
        let take = |path: PathBuf| moved(&path).unwrap_or(path);
        let files = std::mem::take(&mut *self.files.borrow_mut());
        let files = files.into_iter().map(|(path, file)| (take(path), file));
        *self.files.borrow_mut() = files.collect();
        let folders = std::mem::take(&mut *self.folders.borrow_mut());
        *self.folders.borrow_mut() = folders.into_iter().map(take).collect();
        let modes = std::mem::take(&mut *self.modes.borrow_mut());
        let modes = modes.into_iter().map(|(path, mode)| (take(path), mode));
        *self.modes.borrow_mut() = modes.collect();
        let mut rivals = self.rivals.borrow_mut();
        if rivals.front().is_some_and(|(folder, _)| folder == from)
            && let Some((_, file)) = rivals.pop_front()
        {
            self.put(&file, b"theirs".to_vec(), false);
        }
        Ok(())
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.files.borrow_mut().remove(path);
        self.private.borrow_mut().remove(path);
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

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        if self.undeletable.contains(path) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.files
            .borrow_mut()
            .retain(|file, _| !file.starts_with(path));
        self.folders
            .borrow_mut()
            .retain(|folder| !folder.starts_with(path));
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

    fn set_mode(&self, path: &Path, mode: SharedMode) -> io::Result<()> {
        if self.links.contains_key(path) || !self.exists(path) {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        self.modes.borrow_mut().insert(path.to_path_buf(), mode);
        if let Some(file) = self.files.borrow_mut().get_mut(path) {
            file.executable = mode == SharedMode::Runs;
        }
        Ok(())
    }

    fn read_line(&self) -> io::Result<Option<String>> {
        read_answer(&mut *self.input.borrow_mut())
    }

    fn pause(&self, duration: Duration) {
        self.pauses.borrow_mut().push(duration);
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
