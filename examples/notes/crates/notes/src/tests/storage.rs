use std::fs;
use std::path::{Path, PathBuf};

use crate::note::{MAX_FILE_BYTES, Note};
use crate::storage::{Loaded, delete, load, save};

/// A folder that goes when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Folder {
        let name = format!("framebind-notes-{}-{test}", std::process::id());
        Folder(std::env::temp_dir().join(name))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn note(id: u64) -> Note {
    Note {
        id,
        created_ms: 100 - id,
        title: format!("Note {id}"),
        ..Note::default()
    }
}

#[test]
fn the_newest_note_comes_first() {
    let folder = Folder::new("newest");
    let empty = Loaded {
        notes: Vec::new(),
        unread: Vec::new(),
    };
    assert_eq!(load(folder.path()).ok(), Some(empty));
    for id in [2, 10, 1] {
        save(folder.path(), &note(id)).expect("a note is saved");
    }
    let loaded = load(folder.path()).expect("the folder is read");
    assert_eq!(loaded.notes, [note(1), note(2), note(10)]);
}

#[test]
fn a_save_replaces_the_file_and_leaves_no_other() {
    let folder = Folder::new("replace");
    load(folder.path()).expect("the folder is made");
    save(folder.path(), &note(1)).expect("a note is saved");
    let changed = Note {
        text: "More".to_owned(),
        ..note(1)
    };
    save(folder.path(), &changed).expect("and saved again");
    assert_eq!(fs::read_dir(folder.path()).expect("a folder").count(), 1);
    assert_eq!(load(folder.path()).expect("a folder").notes, [changed]);
}

#[test]
fn a_file_that_is_no_note_is_counted_and_left_alone() {
    let folder = Folder::new("hostile");
    load(folder.path()).expect("the folder is made");
    save(folder.path(), &note(1)).expect("a note is saved");
    let at = |name: &str| folder.path().join(name);
    fs::write(at("0000000000000002.note"), "damaged").expect("a file is written");
    let too_long = vec![b'x'; MAX_FILE_BYTES + 1];
    fs::write(at("0000000000000003.note"), too_long).expect("a file is written");
    fs::create_dir(at("0000000000000004.note")).expect("a folder is made");
    // Names the app never makes.
    let others = [
        "7.note",
        "00000000000000AB.note",
        "+000000000000001.note",
        "read me.tmp",
    ];
    for name in others {
        fs::write(at(name), "other").expect("a file is written");
    }

    let mut loaded = load(folder.path()).expect("the folder is read");
    loaded.unread.sort_unstable();
    assert_eq!(loaded.notes, [note(1)]);
    assert_eq!(loaded.unread, [2, 3, 4]);
    let damaged = fs::read(at("0000000000000002.note")).ok();
    assert_eq!(damaged, Some(b"damaged".to_vec()));
    assert!(others.iter().all(|name| at(name).exists()));
}

/// Text that no list shows would outlive its note.
#[test]
fn an_unfinished_file_does_not_stay() {
    let folder = Folder::new("unfinished");
    load(folder.path()).expect("the folder is made");
    let unfinished = folder.path().join("0000000000000001.tmp");
    let leave_one = || fs::write(&unfinished, "text").expect("a file is written");

    // A folder in the note's place makes the last step of a save fail.
    let taken = folder.path().join("0000000000000001.note");
    fs::create_dir_all(taken.join("full")).expect("a folder is made");
    assert!(save(folder.path(), &note(1)).is_err());
    assert!(!unfinished.exists(), "after a failed save");
    fs::remove_dir_all(taken).expect("the folder goes");

    leave_one();
    assert!(delete(folder.path(), 1).is_ok());
    assert!(!unfinished.exists(), "after a delete");
    leave_one();
    load(folder.path()).expect("the folder is read");
    assert!(!unfinished.exists(), "after a start");
}

#[test]
fn deleting_a_note_that_was_never_saved_is_no_error() {
    let folder = Folder::new("delete");
    load(folder.path()).expect("the folder is made");
    save(folder.path(), &note(1)).expect("a note is saved");
    assert!(delete(folder.path(), 1).is_ok());
    assert!(delete(folder.path(), 1).is_ok());
    assert!(load(folder.path()).expect("a folder").notes.is_empty());
}
