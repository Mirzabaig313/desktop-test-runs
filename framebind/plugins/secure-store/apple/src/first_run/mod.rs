//! A new install on an iPhone starts empty.
//!
//! The system keeps an app's keychain items when the app is deleted, and deletes the app's folder.
//! So a new install would find the secrets of the old one, perhaps another person's. This rule
//! erases them. **It is the one place that deletes what the app did not ask to delete, and that
//! cannot be undone.** It is compiled for the iPhone, its simulator and the tests only.
//!
//! A new install is one whose marker, a file in the app's folder, is certainly missing:
//!
//! 1. Open the marker. If it is there, erase nothing. Only "no such file" goes on: **any other
//!    answer erases nothing** and is the call's error.
//! 2. Look in the keychain for the note (below). If it is there, erase nothing. Only "not found"
//!    goes on.
//! 3. Make the folder, one level of it, and the pending file. This shows that "no such file" was
//!    said of the app's own folder: a wrong path or a closed folder fails here, before anything is
//!    erased.
//! 4. Delete every item of the app. After any answer but success or "none found" the call ends in
//!    an error, and the next one begins at 1.
//! 5. Rename the pending file to the marker, then sync the marker, its folder and the folder's
//!    parent.
//!
//! No put runs before the marker is there and synced ([`FirstRun::prepare_a_put`]). So wherever the
//! process is killed or the power goes, the next start finds the marker or there is no secret of
//! this install to lose.
//!
//! **A disk that cannot sync** could lose the marker in a power cut, and the next start would then
//! erase a stored secret. No iPhone has one, but a simulator can. There a note goes into the
//! keychain before the first put, and nothing is erased where it is found. A new install there
//! finds the secrets of the old one.
//!
//! **Not for an iPhone app on a Mac.** The app's Mac build shares the keychain, the access group
//! and the service with it, but not the folder, so the rule would erase the Mac app's secrets.
//! [`FirstRun::unless_on_a_mac`] gives no rule there.
//!
//! One lock of the process covers the rule from the first look to the last step, since an `unlock`
//! of one half can run beside a call of another. The lock of the keychain's calls is taken under
//! it, never the other way round.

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

pub(crate) type FileAnswer = Result<(), ErrorKind>;

/// The app's folder that holds the marker. Each call is one step of the system's.
pub(crate) trait Folder: Send + Sync + 'static {
    /// Opens the marker and closes it.
    fn open_marker(&self) -> FileAnswer;
    /// The parent has to be there.
    fn make_folder(&self) -> FileAnswer;
    /// Takes a pending file that is there.
    fn make_pending(&self) -> FileAnswer;
    fn rename_pending_to_marker(&self) -> FileAnswer;
    /// The three syncs are `Unsupported` where the file system cannot sync.
    fn sync_marker(&self) -> FileAnswer;
    fn sync_folder(&self) -> FileAnswer;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// This install has run before.
    KeepItems,
    SeekNote,
    MakeFolder,
    MakePending,
    Erase,
    Rename,
    StartedEmpty,
    Stop(ErrorCode),
}

/// Only a marker and a note that are certainly missing lead to [`Next::Erase`], and only by way of
/// a pending file.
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Progress {
    #[default]
    Unfinished,
    /// The items are this install's. The marker may not be on the disk.
    Finished,
    /// The marker is on the disk, or the note is in the keychain: a put may run.
    Safe,
}

/// Shared by every half of the app.
#[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
static PROGRESS: Mutex<Progress> = Mutex::new(Progress::Unfinished);

pub(crate) struct FirstRun {
    folder: Arc<dyn Folder>,
    progress: &'static Mutex<Progress>,
}

impl FirstRun {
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

    /// Runs the rule, unless this process has finished it. After an error the next call begins
    /// again.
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

    /// Makes sure that the next start does not erase what a put is about to store. It erases
    /// nothing.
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

    /// After the app emptied its folder.
    fn make_marker(&self) -> FileAnswer {
        match self.folder.make_folder() {
            Ok(()) | Err(ErrorKind::AlreadyExists) => {}
            failed => return failed,
        }
        self.folder.make_pending()?;
        self.folder.rename_pending_to_marker()
    }

    /// Puts the marker on the disk, or the note in the keychain where the disk cannot sync.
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
