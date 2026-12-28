//! The notes in memory, and the order in which their files are written.

use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;

use framebind_core::{
    CloseHold, Scope, Signal, create_scope, on_window_close, signal, spawn, untrack,
};

use crate::note::{Note, NoteId, Protection};
use crate::storage::{self, MAX_NOTES};

/// Whether the notes outlast the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kept {
    /// The files are being read.
    Opening,
    Yes,
    /// The system gave the app no folder.
    NoFolder,
    /// The folder could not be read. Nothing is written.
    Unreadable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    Save(NoteId),
    Delete(NoteId),
}

impl Job {
    fn id(self) -> NoteId {
        match self {
            Job::Save(id) | Job::Delete(id) => id,
        }
    }
}

/// Runs after a job, and hears whether it was done.
type Then = Option<Box<dyn FnOnce(bool)>>;

/// The app's notes. A copy is the same book.
#[derive(Clone, Copy)]
pub(crate) struct NoteBook {
    /// The newest first.
    pub(crate) notes: Signal<Vec<Note>>,
    pub(crate) kept: Signal<Kept>,
    /// The notes that are not shown, since their files could not be read.
    pub(crate) unread: Signal<Vec<NoteId>>,
    folder: Signal<Option<PathBuf>>,
    /// The last job of each note, when it failed.
    failed: Signal<Vec<Job>>,
    /// One runs at a time, so an older save never lands on a newer one.
    jobs: Signal<VecDeque<(Job, Then)>>,
    is_writing: Signal<bool>,
    /// What follows the job that runs.
    then: Signal<Then>,
    /// How many calls of [`NoteBook::spawn`] have not ended.
    running: Signal<usize>,
    /// Keeps a closing window waiting while anything runs.
    close: Signal<Option<CloseHold>>,
    /// The app's own scope: work goes on when the screen that asked for it closes.
    scope: Scope,
}

impl NoteBook {
    pub(crate) fn open(folder: Option<PathBuf>) -> NoteBook {
        let book = NoteBook {
            notes: signal(Vec::new()),
            kept: signal(Kept::Opening),
            unread: signal(Vec::new()),
            folder: signal(folder.clone()),
            failed: signal(Vec::new()),
            jobs: signal(VecDeque::new()),
            is_writing: signal(false),
            then: signal(None),
            running: signal(0),
            close: signal(None),
            scope: create_scope(None),
        };
        on_window_close(move |hold| {
            book.close.set(Some(hold));
            book.let_close();
        });
        let Some(folder) = folder else {
            book.kept.set(Kept::NoFolder);
            return book;
        };
        let load = move || storage::load(&folder);
        let is_started = book.spawn(load, move |loaded| match loaded {
            Ok(loaded) => {
                book.notes.set(loaded.notes);
                book.unread.set(loaded.unread);
                book.kept.set(Kept::Yes);
            }
            Err(_) => book.keep_nothing(),
        });
        if !is_started {
            book.keep_nothing();
        }
        book
    }

    fn keep_nothing(self) {
        self.folder.set(None);
        self.kept.set(Kept::Unreadable);
    }

    /// Lets a closing window go once nothing runs. A save that waits starts as another one ends.
    fn let_close(self) {
        if self.running.get_untracked() == 0 {
            self.close.set(None);
        }
    }

    /// `spawn` in the app's scope. A window that closes meanwhile waits for it.
    pub(crate) fn spawn<T: Send + 'static>(
        self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(T) + 'static,
    ) -> bool {
        let done = move |value| {
            done(value);
            self.running.update(|running| *running -= 1);
            self.let_close();
        };
        let is_started = self.scope.run(|| spawn(work, done));
        if is_started {
            self.running.update(|running| *running += 1);
        }
        is_started
    }

    /// Reads a note, and follows it when a binding calls this. `None` once it is deleted.
    pub(crate) fn with_note<R>(self, id: NoteId, read: impl FnOnce(&Note) -> R) -> Option<R> {
        self.notes
            .with(|notes| notes.iter().find(|note| note.id == id).map(read))
    }

    pub(crate) fn password(self, id: NoteId) -> Option<Protection> {
        self.with_note(id, |note| note.password).flatten()
    }

    /// Makes a blank note. `None` when the book is full.
    pub(crate) fn create(self) -> Option<NoteId> {
        let unread = self.unread.get_untracked();
        if self.notes.with(Vec::len) + unread.len() >= MAX_NOTES {
            return None;
        }
        // An id has to be unique and is no secret, so the random keys of a hasher are enough.
        let id = loop {
            let id = RandomState::new().hash_one(0);
            if !unread.contains(&id) && self.with_note(id, |_| ()).is_none() {
                break id;
            }
        };
        self.notes.update(|notes| notes.insert(0, Note::new(id)));
        Some(id)
    }

    /// Changes a note and saves it. Does nothing when the note is gone or stays the same.
    pub(crate) fn edit(self, id: NoteId, change: impl FnOnce(&mut Note)) {
        if self.change(id, change) {
            self.queue(Job::Save(id), None);
        }
    }

    /// Changes a note, and runs `then` once it is on the disk, or with false if that failed.
    pub(crate) fn edit_then(
        self,
        id: NoteId,
        change: impl FnOnce(&mut Note),
        then: impl FnOnce(bool) + 'static,
    ) {
        self.change(id, change);
        self.queue(Job::Save(id), Some(Box::new(then)));
    }

    /// Whether that changed anything.
    fn change(self, id: NoteId, change: impl FnOnce(&mut Note)) -> bool {
        let Some(old) = untrack(|| self.with_note(id, Note::clone)) else {
            return false;
        };
        let mut new = old.clone();
        change(&mut new);
        if new == old {
            return false;
        }
        self.notes.update(|notes| {
            if let Some(note) = notes.iter_mut().find(|note| note.id == id) {
                *note = new;
            }
        });
        true
    }

    /// Deletes a note. Its password is deleted already, or given up.
    pub(crate) fn delete(self, id: NoteId) {
        if self.folder.with(Option::is_none) {
            self.forget(id);
        } else {
            self.queue(Job::Delete(id), None);
        }
    }

    pub(crate) fn has_failed(self) -> bool {
        !self.failed.with(Vec::is_empty)
    }

    pub(crate) fn try_again(self) {
        for job in self.failed.get_untracked() {
            self.queue(job, None);
        }
    }

    fn forget(self, id: NoteId) {
        self.notes
            .update(|notes| notes.retain(|note| note.id != id));
    }

    fn queue(self, job: Job, then: Then) {
        if self.folder.with(Option::is_none) {
            return;
        }
        self.jobs.update(|jobs| {
            // A save writes the note as it is by then, so one that waits is enough.
            if then.is_some() || !jobs.iter().any(|(waiting, _)| *waiting == job) {
                jobs.push_back((job, then));
            }
        });
        self.run_next();
    }

    fn run_next(self) {
        if self.is_writing.get_untracked() {
            return;
        }
        let Some((job, then)) = self.jobs.try_update(VecDeque::pop_front).flatten() else {
            return;
        };
        let Some(folder) = self.folder.get_untracked() else {
            return;
        };
        self.is_writing.set(true);
        self.then.set(then);
        let note = untrack(|| self.with_note(job.id(), Note::clone));
        let work = move || match (job, note) {
            (Job::Save(_), Some(note)) => storage::save(&folder, &note).is_ok(),
            (Job::Save(_), None) => true,
            (Job::Delete(id), _) => storage::delete(&folder, id).is_ok(),
        };
        if !self.spawn(work, move |is_done| self.finish(job, is_done)) {
            self.finish(job, false);
        }
    }

    fn finish(self, job: Job, is_done: bool) {
        self.failed.update(|failed| {
            failed.retain(|other| other.id() != job.id());
            if !is_done {
                failed.push(job);
            }
        });
        if is_done && matches!(job, Job::Delete(_)) {
            self.forget(job.id());
        }
        self.is_writing.set(false);
        if let Some(then) = self.then.try_update(Option::take).flatten() {
            then(is_done);
        }
        self.run_next();
    }
}
