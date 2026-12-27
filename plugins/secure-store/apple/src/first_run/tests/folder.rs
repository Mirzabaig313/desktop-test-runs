//! The marker's folder over real files, in a temporary folder.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::first_run::Folder;
use crate::first_run::folder::MarkerFolder;

const MARKER: &str = "secure-store-installed";
const PENDING: &str = "secure-store-pending";

/// A folder of this test's own, gone when it drops.
struct Home(PathBuf);

impl Home {
    fn new() -> Home {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("framebind-first-run-{}-{count}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).expect("a new folder");
        Home(path)
    }

    /// The app's folder in it, which is not there.
    fn support(&self) -> PathBuf {
        self.0.join("Application Support")
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("the test's folder goes");
    }
}

fn at(path: &Path) -> impl Folder + use<> {
    let path = path.to_owned();
    MarkerFolder::new(move || Some(path.clone()))
}

#[test]
fn the_steps_leave_a_marker() {
    let home = Home::new();
    let support = home.support();
    let folder = at(&support);
    assert_eq!(folder.open_marker(), Err(ErrorKind::NotFound));
    assert_eq!(folder.make_folder(), Ok(()));
    assert_eq!(folder.open_marker(), Err(ErrorKind::NotFound));
    assert_eq!(folder.make_pending(), Ok(()));
    assert_eq!(folder.rename_pending_to_marker(), Ok(()));
    assert_eq!(folder.sync_marker(), Ok(()));
    assert_eq!(folder.sync_folder(), Ok(()));
    assert_eq!(folder.sync_parent(), Ok(()));
    assert_eq!(folder.open_marker(), Ok(()));
    let marker = fs::read(support.join(MARKER)).expect("the marker");
    assert!(!marker.is_empty(), "a backup can leave an empty file out");
    assert!(!support.join(PENDING).exists());
}

#[test]
fn what_is_there_is_said_so() {
    let home = Home::new();
    let folder = at(&home.support());
    folder.make_folder().expect("a new folder");
    assert_eq!(folder.make_folder(), Err(ErrorKind::AlreadyExists));
}

/// A run that ended early left it, perhaps with nothing in it.
#[test]
fn a_pending_file_that_is_there_is_taken() {
    let home = Home::new();
    let folder = at(&home.support());
    folder.make_folder().expect("a new folder");
    fs::write(home.support().join(PENDING), "").expect("an empty file");
    assert_eq!(folder.make_pending(), Ok(()));
    let pending = fs::read(home.support().join(PENDING)).expect("the file");
    assert!(!pending.is_empty());
}

#[test]
fn a_missing_folder_cannot_be_synced() {
    let home = Home::new();
    assert_eq!(at(&home.support()).sync_folder(), Err(ErrorKind::NotFound));
    assert_eq!(
        at(&home.support()).sync_parent(),
        Ok(()),
        "its parent is there"
    );
    let deeper = at(&home.support().join("Application Support"));
    assert_eq!(deeper.sync_parent(), Err(ErrorKind::NotFound));
}

/// What the system keeps in no file system of a disk takes no sync, so an answer that is no `Ok`
/// shows that the system was asked. Linux says that it cannot; macOS has several numbers for it.
#[test]
fn each_sync_asks_the_system() {
    let home = Home::new();
    std::os::unix::fs::symlink("/dev/null", home.0.join(MARKER)).expect("a link");
    let is_apple = cfg!(target_vendor = "apple");
    let unsynced = Path::new(if is_apple { "/dev" } else { "/proc/self" });
    for answer in [
        at(&home.0).sync_marker(),
        at(unsynced).sync_folder(),
        at(&unsynced.join("fd")).sync_parent(),
    ] {
        assert!(answer.is_err());
        assert!(is_apple || answer == Err(ErrorKind::Unsupported));
    }
}

/// A wrong path must not become a folder that can be written: the rule would erase then.
#[test]
fn a_folder_without_its_parent_is_not_made() {
    let home = Home::new();
    let folder = at(&home.0.join("no such container").join("Application Support"));
    assert_eq!(folder.open_marker(), Err(ErrorKind::NotFound));
    assert_eq!(folder.make_folder(), Err(ErrorKind::NotFound));
    assert_eq!(folder.make_pending(), Err(ErrorKind::NotFound));
}

#[test]
fn a_file_in_the_folders_place_is_an_error() {
    let home = Home::new();
    fs::write(home.support(), "").expect("a file");
    let folder = at(&home.support());
    assert_eq!(folder.open_marker(), Err(ErrorKind::NotADirectory));
    assert_eq!(folder.make_pending(), Err(ErrorKind::NotADirectory));
}

#[test]
fn a_missing_marker_cannot_be_synced() {
    let home = Home::new();
    let folder = at(&home.support());
    folder.make_folder().expect("a new folder");
    assert_eq!(folder.sync_marker(), Err(ErrorKind::NotFound));
    assert_eq!(folder.rename_pending_to_marker(), Err(ErrorKind::NotFound));
}

/// "No such file" would be the first step to an erase, and "unsupported" would leave a note.
#[test]
fn no_path_is_never_no_such_file() {
    let relative = || Some(PathBuf::from("Application Support"));
    let paths: [fn() -> Option<PathBuf>; 2] = [|| None, relative];
    for path in paths {
        let folder = MarkerFolder::new(path);
        for answer in [
            folder.open_marker(),
            folder.make_folder(),
            folder.make_pending(),
            folder.rename_pending_to_marker(),
            folder.sync_marker(),
            folder.sync_folder(),
            folder.sync_parent(),
        ] {
            assert_eq!(answer, Err(ErrorKind::Other));
        }
    }
}
