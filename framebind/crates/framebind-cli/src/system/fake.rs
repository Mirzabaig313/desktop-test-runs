//! The machine of the unit tests: files in memory, prepared answers for each run of a tool, and a
//! record of every run.
//!
//! An invocation of a fake Mac or Linux machine is recorded with `/`, also when the tests run on
//! Windows, where `Path::join` writes `\`. Nothing else is rewritten.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::{
    Captured, EntryKind, ErrorTo, FirstEnd, Followed, Invocation, MAX_READ_BYTES, Os, SharedMode,
    Status, System, check_read_length, read_answer, refuse_unsafe_batch, too_large,
};

use super::real::work_folder_name;

/// How many links [`System::resolve`] follows before it gives up.
const MAX_FAKE_LINK_STEPS: usize = 40;

/// The method of [`System`] that started a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunMode {
    Captured,
    OutputCaptured,
    Server,
    Streamed,
    Lines,
    /// With the limit in milliseconds.
    LinesWithin(Option<u32>),
    Followed,
    Supervised,
}

type AnswerKey = (PathBuf, Vec<OsString>);

#[derive(Debug, Clone)]
struct FakeFile {
    bytes: Vec<u8>,
    executable: bool,
}

/// What a watched file held, and whether it was private. `None` when it was not there.
pub(crate) type Noted = Option<(Vec<u8>, bool)>;

/// The fake machine. The setters return `&mut Self` for chaining.
#[derive(Debug)]
pub(crate) struct FakeSystem {
    os: Os,
    variables: HashMap<String, OsString>,
    current_folder: PathBuf,
    files: RefCell<BTreeMap<PathBuf, FakeFile>>,
    folders: RefCell<BTreeSet<PathBuf>>,
    answers: RefCell<HashMap<AnswerKey, VecDeque<Captured>>>,
    invocations: RefCell<Vec<(RunMode, Invocation)>>,
    /// The number of files when each recorded run started.
    files_at_runs: RefCell<Vec<usize>>,
    /// Folders whose listing fails.
    unlistable: BTreeSet<PathBuf>,
    /// Links that point nowhere. [`System::exists`] does not see them, but nothing can be made
    /// there.
    dangling: BTreeSet<PathBuf>,
    input: RefCell<VecDeque<u8>>,
    /// From the path of each link to its target.
    links: BTreeMap<PathBuf, PathBuf>,
    /// Makes [`System::current_dir`] fail.
    current_folder_unreadable: bool,
    /// Files whose [`System::replace`] fails.
    unreplaceable: BTreeSet<PathBuf>,
    /// The durations asked of [`System::pause`].
    pauses: RefCell<Vec<Duration>>,
    /// Files a tool writes when it runs with exactly these arguments.
    effects: HashMap<AnswerKey, Vec<(PathBuf, Vec<u8>)>>,
    /// Files made with [`System::write_private`].
    private: RefCell<BTreeSet<PathBuf>>,
    /// Every path [`System::read`] was asked for.
    reads: RefCell<Vec<PathBuf>>,
    /// Files that are noted as each run starts.
    watched: Vec<PathBuf>,
    snapshots: RefCell<Vec<Vec<Noted>>>,
    /// Runs that end only at their limit.
    endless: BTreeSet<AnswerKey>,
    /// Files of other runs, each with the folder whose rename makes it appear.
    rivals: RefCell<VecDeque<(PathBuf, PathBuf)>>,
    /// The modes given with [`System::set_mode`].
    modes: RefCell<BTreeMap<PathBuf, SharedMode>>,
    /// Paths in use, with how many renames are still refused and the Windows error number, or
    /// `None` for `PermissionDenied`.
    busy: RefCell<BTreeMap<PathBuf, (u32, Option<i32>)>>,
    /// Folders whose removal fails.
    undeletable: BTreeSet<PathBuf>,
    /// A rename onto a folder is `PermissionDenied`, as on Windows, instead of `DirectoryNotEmpty`.
    denies_taken_places: bool,
    /// Paths that are neither a file nor a folder.
    special: BTreeSet<PathBuf>,
    /// Folders that [`System::create_dir_all`] does not make and reports as made.
    merged: BTreeSet<PathBuf>,
    /// Every rename that was done.
    renames: RefCell<Vec<(PathBuf, PathBuf)>>,
}

impl FakeSystem {
    /// An empty machine, in its root folder.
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
            special: BTreeSet::new(),
            merged: BTreeSet::new(),
            renames: RefCell::default(),
        }
    }

    pub(crate) fn variable(&mut self, name: &str, value: &str) -> &mut Self {
        self.variables.insert(name.to_owned(), value.into());
        self
    }

    pub(crate) fn current_folder(&mut self, path: &str) -> &mut Self {
        self.current_folder = PathBuf::from(path);
        self
    }

    pub(crate) fn file(&mut self, path: &Path, bytes: &[u8]) -> &mut Self {
        self.put(path, bytes.to_vec(), false);
        self
    }

    pub(crate) fn executable(&mut self, path: &Path) -> &mut Self {
        self.put(path, Vec::new(), true);
        self
    }

    /// [`System::is_executable`] cannot tell on Windows, where it is true for every file.
    pub(crate) fn has_executable_bit(&self, path: &Path) -> bool {
        self.files
            .borrow()
            .get(path)
            .is_some_and(|file| file.executable)
    }

    pub(crate) fn folder(&mut self, path: &Path) -> &mut Self {
        self.add_folders(path);
        self
    }

    /// Queues an answer to a run of `program` with exactly `arguments`. The last one answers every
    /// later run too.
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

    /// Makes a run of `program` with exactly `arguments` write a file.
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

    /// Makes a run of `program` with exactly `arguments` go on until its limit. No time passes.
    pub(crate) fn endless(&mut self, program: &str, arguments: &[&str]) -> &mut Self {
        let key = self.answer_key(program, arguments);
        self.endless.insert(key);
        self
    }

    /// Like [`Self::answer`], but drops the answers queued before.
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

    /// Makes the listing of `path` fail.
    pub(crate) fn unlistable(&mut self, path: &Path) -> &mut Self {
        self.unlistable.insert(path.to_path_buf());
        self
    }

    /// Puts a link that points nowhere at `path`.
    pub(crate) fn dangling(&mut self, path: &Path) -> &mut Self {
        self.dangling.insert(path.to_path_buf());
        self
    }

    /// Removes a file, or a folder with everything in it.
    pub(crate) fn remove(&mut self, path: &Path) -> &mut Self {
        self.files
            .get_mut()
            .retain(|file, _| !file.starts_with(path));
        self.folders
            .get_mut()
            .retain(|folder| !folder.starts_with(path));
        self
    }

    /// Puts a link at `path`, which only [`System::resolve`] follows. Methods that refuse links
    /// refuse it.
    pub(crate) fn link(&mut self, path: &Path, target: &Path) -> &mut Self {
        self.links.insert(path.to_path_buf(), target.to_path_buf());
        self
    }

    /// Makes `file` appear when `folder` is next renamed, as if another run had made it. Several
    /// are used in order.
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

    /// Like [`Self::busy`], with the Windows error `number`.
    pub(crate) fn locked(&mut self, path: &Path, times: u32, number: i32) -> &mut Self {
        let refusal = (times, Some(number));
        self.busy.get_mut().insert(path.to_path_buf(), refusal);
        self
    }

    /// Makes the removal of `folder` fail.
    pub(crate) fn undeletable(&mut self, folder: &Path) -> &mut Self {
        self.undeletable.insert(folder.to_path_buf());
        self
    }

    /// Makes a rename onto a folder `PermissionDenied`, as on Windows.
    pub(crate) fn denies_taken_places(&mut self) -> &mut Self {
        self.denies_taken_places = true;
        self
    }

    /// Puts something at `path` that is neither a file nor a folder.
    pub(crate) fn special(&mut self, path: &Path) -> &mut Self {
        self.special.insert(path.to_path_buf());
        self.file(path, b"")
    }

    /// Takes the name of the folder `path` for that of another one that is there, as a disk can
    /// with two spellings of a letter.
    pub(crate) fn merges(&mut self, path: &Path) -> &mut Self {
        self.merged.insert(path.to_path_buf());
        self
    }

    pub(crate) fn renames(&self) -> Vec<(PathBuf, PathBuf)> {
        self.renames.borrow().clone()
    }

    pub(crate) fn unlink(&mut self, path: &Path) -> &mut Self {
        self.links.remove(path);
        self
    }

    pub(crate) fn current_folder_unreadable(&mut self) -> &mut Self {
        self.current_folder_unreadable = true;
        self
    }

    /// Makes [`System::replace`] of `path` fail.
    pub(crate) fn refuse_replace(&mut self, path: &Path) -> &mut Self {
        self.unreplaceable.insert(path.to_path_buf());
        self
    }

    /// Adds a line to standard input.
    pub(crate) fn input(&mut self, line: &str) -> &mut Self {
        let input = self.input.get_mut();
        input.extend(line.as_bytes());
        input.push_back(b'\n');
        self
    }

    /// Every run so far, in order.
    pub(crate) fn invocations(&self) -> Vec<Invocation> {
        self.recorded()
            .into_iter()
            .map(|(_, invocation)| invocation)
            .collect()
    }

    /// Every run so far, with the method that started it.
    pub(crate) fn recorded(&self) -> Vec<(RunMode, Invocation)> {
        self.invocations.borrow().clone()
    }

    /// How many files there were when each run started.
    pub(crate) fn files_at_runs(&self) -> Vec<usize> {
        self.files_at_runs.borrow().clone()
    }

    /// Whether [`System::write_private`] made the file.
    pub(crate) fn is_private(&self, path: &Path) -> bool {
        self.private.borrow().contains(path)
    }

    pub(crate) fn mode(&self, path: &Path) -> Option<SharedMode> {
        self.modes.borrow().get(path).copied()
    }

    /// Notes `path` as each run starts, for files that are gone when the command ends.
    pub(crate) fn watch(&mut self, path: &Path) -> &mut Self {
        self.watched.push(path.to_path_buf());
        self
    }

    /// What each watched file held when each run started.
    pub(crate) fn watched_at_runs(&self) -> Vec<Vec<Noted>> {
        self.snapshots.borrow().clone()
    }

    pub(crate) fn reads(&self) -> Vec<PathBuf> {
        self.reads.borrow().clone()
    }

    pub(crate) fn pauses(&self) -> Vec<Duration> {
        self.pauses.borrow().clone()
    }

    pub(crate) fn file_paths(&self) -> Vec<PathBuf> {
        self.files.borrow().keys().cloned().collect()
    }

    /// The key of a run whose paths a test writes with `/`.
    fn answer_key(&self, program: &str, arguments: &[&str]) -> AnswerKey {
        let run = self.on_this_machine(&Invocation::new(program, "").args(arguments));
        (run.program, run.arguments)
    }

    /// With `/` as the separator when the fake machine is not Windows.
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

    /// A folder or a link is `InvalidInput`.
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

    /// Records the run and returns its answer.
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

/// Writes this machine's separators as `/`, to compare a printed path with one expected text.
pub(crate) fn in_unix_form(text: &str) -> String {
    text.replace(MAIN_SEPARATOR, "/")
}

/// A text that is not UTF-8 stays as it is.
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

    /// Windows ignores the case of a variable's name.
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
        // Joining an empty path leaves a trailing separator, which `components` drops.
        let mut resolved: PathBuf = resolved.components().collect();
        if self.os != Os::Windows && cfg!(windows) {
            // `join` writes `\` here, also for the paths of a fake Mac.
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

    fn kind(&self, path: &Path) -> io::Result<EntryKind> {
        if self.links.contains_key(path) || self.dangling.contains(path) {
            Ok(EntryKind::Link)
        } else if self.special.contains(path) {
            Ok(EntryKind::Other)
        } else if self.is_file(path) {
            Ok(EntryKind::File)
        } else if self.exists(path) {
            Ok(EntryKind::Folder)
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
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

    fn capture_output(&self, invocation: &Invocation) -> io::Result<Captured> {
        let mut captured = self.answer_for(invocation, RunMode::OutputCaptured)?;
        captured.error.clear();
        Ok(captured)
    }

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

    /// Starts also when no answer was prepared.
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

    /// The app ends first, unless the log's answer is a failure.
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

    /// As process 1, on its first try.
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
            // `components` drops the separator that joining an empty path leaves.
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
        if self.merged.contains(path) {
            return Ok(());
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
        if self.merged.contains(path) {
            return Ok(());
        }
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
    /// A run that printed `output` and `error` and exited with `code`.
    pub(crate) fn exited(code: i32, output: &str, error: &str) -> Self {
        Self {
            status: Status { code: Some(code) },
            output: output.as_bytes().to_vec(),
            error: error.as_bytes().to_vec(),
        }
    }
}

/// A temporary folder for the tests of the real port, removed on drop.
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

/// An argument that is not UTF-8.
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
