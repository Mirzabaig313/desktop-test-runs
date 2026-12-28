//! A new install on an iPhone starts empty.
//!
//! The system keeps an app's keychain items when the app is deleted, and deletes the app's folder.
//! So a new install would find the secrets of the old one, perhaps another person's. This rule
//! erases them. **It is the one place that deletes what the app did not ask to delete, and what it
//! deletes is gone for good.** It is compiled for the iPhone, its simulator and the tests only.
//!
//! A new install is told by one file that is certainly missing, the marker, which stands in the
//! app's folder from the first call on:
//!
//! 1. Open the marker. It is there: this install has run before, and nothing is erased. The system
//!    says "no such file": go on. **Any other answer erases nothing** and is the call's error.
//! 2. Look in the keychain for the note of "Where the disk cannot sync" below. It is there: nothing
//!    is erased. Only "not found" goes on.
//! 3. Make the folder, one level of it, then the pending file; either may be there. A folder that
//!    can be written is what shows that "no such file" was said of the app's own folder: a wrong
//!    path or a folder that is closed fails here, before anything is erased.
//! 4. Delete every item of the app. "None found" is a success. After any other answer the call ends
//!    in an error, and the next one begins at 1.
//! 5. Rename the pending file to the marker, then sync the marker, its folder, and the folder's own
//!    name in its parent.
//!
//! No put comes before the marker is there and synced ([`FirstRun::prepare_a_put`]). So whenever
//! the process is killed or the power goes, either the marker is there at the next start, or no
//! secret of this install is. Each put looks again: an app that emptied its folder gets a new
//! marker and loses nothing, as long as a put comes before its next start.
//!
//! **Where the disk cannot sync.** Every iPhone's file system can. One that answers that it cannot
//! (a simulator's on a network home, say) could lose the marker in a power cut. To refuse every put
//! there would make the store useless, and to go on would let the next start erase a stored secret.
//! So a note goes into the keychain before the first put, beside the items and under a service of
//! its own, and nothing is erased where it is found. The price is that a new install there finds
//! the secrets of the old one.
//!
//! **Not for an iPhone app on a Mac.** A user of a Mac has one keychain, and the app's native Mac
//! build has the same access group and the same service. The iPhone app's folder is another one, so
//! its first run would erase the Mac app's secrets. [`FirstRun::unless_on_a_mac`] gives no rule
//! there.
//!
//! What each answer leads to is [`next`], a function of plain values. [`FirstRun`] does the steps.
//!
//! One lock covers the rule, from the first look to the last step, and it is one for the process:
//! an app can have two halves at once, and an `unlock` of one runs beside a call of the other. It
//! is held while the system works, since what it guards is that no other call does. The lock of the
//! keychain's calls is taken under it, and it is never taken under that one.

#[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), all(test, unix)))]
pub(crate) mod folder;
#[cfg(any(
    all(target_os = "ios", not(target_abi = "macabi")),
    all(test, target_vendor = "apple")
))]
#[expect(unsafe_code, reason = "`mkdir`, declared by hand")]
mod make_one;

use std::io::ErrorKind;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_plugin_secure_store::platform::ErrorCode;

use crate::items::{Items, Status};

/// What the file system answered a step.
pub(crate) type FileAnswer = Result<(), ErrorKind>;

/// The app's folder that holds the marker. Each call is one step of the system's.
pub(crate) trait Folder: Send + Sync + 'static {
    /// Opens the marker and closes it.
    fn open_marker(&self) -> FileAnswer;
    /// Makes the folder in its parent, which has to be there.
    fn make_folder(&self) -> FileAnswer;
    /// Makes the pending file, or takes the one that is there.
    fn make_pending(&self) -> FileAnswer;
    /// Gives the pending file the marker's name.
    fn rename_pending_to_marker(&self) -> FileAnswer;
    /// Puts the marker on the disk. Like the two after it, it is `Unsupported` where the file
    /// system cannot.
    fn sync_marker(&self) -> FileAnswer;
    /// Puts the folder's names on the disk.
    fn sync_folder(&self) -> FileAnswer;
    /// Puts the folder's own name on the disk.
    fn sync_parent(&self) -> FileAnswer;
}

/// A step that was done, with what the system answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Done {
    MarkerOpened(FileAnswer),
    NoteSought(Status),
    FolderMade(FileAnswer),
    PendingMade(FileAnswer),
    Erased(Status),
    Renamed(FileAnswer),
}

/// What comes after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// This install has run before. Its items are its own.
    KeepItems,
    SeekNote,
    MakeFolder,
    MakePending,
    Erase,
    Rename,
    /// The install starts empty, and its marker is there.
    StartedEmpty,
    /// Nothing more is done, and the call ends in this error.
    Stop(ErrorCode),
}

/// The rule. Only a marker and a note that are certainly missing lead to [`Next::Erase`], and only
/// by way of a pending file.
fn next(done: Done) -> Next {
    match done {
        Done::MarkerOpened(Ok(())) => Next::KeepItems,
        Done::MarkerOpened(Err(ErrorKind::NotFound)) => Next::SeekNote,
        Done::NoteSought(Status::SUCCESS) => Next::KeepItems,
        Done::NoteSought(Status::ITEM_NOT_FOUND) => Next::MakeFolder,
        Done::FolderMade(Ok(()) | Err(ErrorKind::AlreadyExists)) => Next::MakePending,
        Done::PendingMade(Ok(())) => Next::Erase,
        Done::Erased(Status::SUCCESS | Status::ITEM_NOT_FOUND) => Next::Rename,
        Done::Renamed(Ok(())) => Next::StartedEmpty,
        Done::NoteSought(status) | Done::Erased(status) => Next::Stop(status.error()),
        Done::MarkerOpened(Err(_))
        | Done::FolderMade(Err(_))
        | Done::PendingMade(Err(_))
        | Done::Renamed(Err(_)) => Next::Stop(ErrorCode::Io),
    }
}

/// How far this process is with the rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Progress {
    /// It has not finished: a call begins at the first step.
    #[default]
    Unfinished,
    /// The items are this install's. The marker may not be on the disk.
    Finished,
    /// The marker is on the disk, or the note is in the keychain: a put may run.
    Safe,
}

/// The process's progress, which every half of the app shares.
#[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
static PROGRESS: Mutex<Progress> = Mutex::new(Progress::Unfinished);

/// The rule over one folder.
pub(crate) struct FirstRun {
    folder: Arc<dyn Folder>,
    progress: &'static Mutex<Progress>,
}

impl FirstRun {
    /// Over the app's own folder.
    #[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
    pub(crate) fn of_the_app() -> Option<FirstRun> {
        let folder = folder::MarkerFolder::new(folder::application_support);
        FirstRun::unless_on_a_mac(crate::bundle::is_on_a_mac(), Arc::new(folder), &PROGRESS)
    }

    /// `None` for an iPhone app that runs on a Mac.
    pub(crate) fn unless_on_a_mac(
        is_on_a_mac: bool,
        folder: Arc<dyn Folder>,
        progress: &'static Mutex<Progress>,
    ) -> Option<FirstRun> {
        (!is_on_a_mac).then_some(FirstRun { folder, progress })
    }

    /// Finishes the rule, unless this process has. After an error the next call begins again.
    pub(crate) fn finish(&self, items: &Items<'_>) -> Result<(), ErrorCode> {
        let mut progress = self.lock();
        if *progress != Progress::Unfinished {
            return Ok(());
        }
        let mut done = Done::MarkerOpened(self.folder.open_marker());
        loop {
            done = match next(done) {
                Next::SeekNote => Done::NoteSought(items.find_note()),
                Next::MakeFolder => Done::FolderMade(self.folder.make_folder()),
                Next::MakePending => Done::PendingMade(self.folder.make_pending()),
                Next::Erase => Done::Erased(items.delete_every_item()),
                Next::Rename => Done::Renamed(self.folder.rename_pending_to_marker()),
                Next::KeepItems => {
                    *progress = Progress::Finished;
                    return Ok(());
                }
                Next::StartedEmpty => {
                    *progress = Progress::Finished;
                    return self.make_safe(&mut progress, items);
                }
                Next::Stop(error) => return Err(error),
            };
        }
    }

    /// Sees to it that the next start does not erase what a put is about to store. It erases
    /// nothing: the rule is finished, so what is there is this install's.
    pub(crate) fn prepare_a_put(&self, items: &Items<'_>) -> Result<(), ErrorCode> {
        let mut progress = self.lock();
        if *progress == Progress::Unfinished {
            return Err(ErrorCode::Unavailable);
        }
        match self.folder.open_marker() {
            Ok(()) => {}
            Err(ErrorKind::NotFound) => {
                *progress = Progress::Finished;
                self.make_marker().map_err(|_| ErrorCode::Io)?;
            }
            Err(_) => return Err(ErrorCode::Io),
        }
        self.make_safe(&mut progress, items)
    }

    /// Makes the marker again, after the app emptied its folder.
    fn make_marker(&self) -> FileAnswer {
        match self.folder.make_folder() {
            Ok(()) | Err(ErrorKind::AlreadyExists) => {}
            failed => return failed,
        }
        self.folder.make_pending()?;
        self.folder.rename_pending_to_marker()
    }

    /// Puts the marker on the disk, or the note in the keychain where the disk cannot.
    fn make_safe(&self, progress: &mut Progress, items: &Items<'_>) -> Result<(), ErrorCode> {
        if *progress == Progress::Safe {
            return Ok(());
        }
        let synced = self
            .folder
            .sync_marker()
            .and_then(|()| self.folder.sync_folder())
            .and_then(|()| self.folder.sync_parent());
        match synced {
            Ok(()) => {}
            Err(ErrorKind::Unsupported) => items.leave_note()?,
            Err(_) => return Err(ErrorCode::Io),
        }
        *progress = Progress::Safe;
        Ok(())
    }

    /// A poisoned lock is taken over: the progress is written after the step it stands for.
    fn lock(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
