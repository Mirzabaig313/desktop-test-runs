//! The folder of notes, one file for each. Call these functions on a worker thread, all but
//! [`lock`].
//!
//! The files are input from outside: a backup, another program or a full disk can have changed
//! them. A file that is not a note stays as it is.

use std::cmp::Reverse;
use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::note::{MAX_FILE_BYTES, Note, NoteId};

/// The most notes the app reads or makes.
pub(crate) const MAX_NOTES: usize = 5_000;

const SAVED: &str = "note";
/// A file that is being written. One that a crash left behind goes at the next start.
const UNFINISHED: &str = "tmp";

#[derive(Debug)]
pub(crate) struct AlreadyOpen;

/// Takes the app's folder for this copy of the app until the file closes, so two copies never
/// write over each other. `None` on a disk that has no locks.
pub(crate) fn lock(folder: &Path) -> Result<Option<File>, AlreadyOpen> {
    let Ok(file) = File::create(folder.join("lock")) else {
        return Ok(None);
    };
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Err(AlreadyOpen),
        Err(TryLockError::Error(_)) => Ok(None),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Loaded {
    /// The newest first.
    pub(crate) notes: Vec<Note>,
    /// The notes whose files were left alone: damaged, of a newer version, or past [`MAX_NOTES`].
    pub(crate) unread: Vec<NoteId>,
}

pub(crate) fn load(folder: &Path) -> io::Result<Loaded> {
    fs::create_dir_all(folder)?;
    let (mut notes, mut unread) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(folder)? {
        let name = entry?.file_name();
        let Some(name) = name.to_str() else { continue };
        if id_of(name, UNFINISHED).is_some() {
            let _ = fs::remove_file(folder.join(name));
        }
        let Some(id) = id_of(name, SAVED) else {
            continue;
        };
        match read(folder, id).filter(|_| notes.len() < MAX_NOTES) {
            Some(note) => notes.push(note),
            None => unread.push(id),
        }
    }
    notes.sort_by_key(|note| Reverse((note.created_ms, note.id)));
    Ok(Loaded { notes, unread })
}

/// Replaces the note's file in one step, so a crash leaves the old one or the new one.
pub(crate) fn save(folder: &Path, note: &Note) -> io::Result<()> {
    let unfinished = path_of(folder, note.id, UNFINISHED);
    let saved = write(&unfinished, &note.encode())
        .and_then(|()| fs::rename(&unfinished, path_of(folder, note.id, SAVED)));
    if saved.is_err() {
        // The text must not stay in a file that no list shows.
        let _ = fs::remove_file(&unfinished);
    }
    saved
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Deletes the note's files. A note that was never saved has none.
pub(crate) fn delete(folder: &Path, id: NoteId) -> io::Result<()> {
    for kind in [UNFINISHED, SAVED] {
        match fs::remove_file(path_of(folder, id, kind)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

fn read(folder: &Path, id: NoteId) -> Option<Note> {
    let path = path_of(folder, id, SAVED);
    // Opening something other than a file, such as a pipe, could wait for ever.
    if !fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    Note::decode(id, &bytes)
}

fn path_of(folder: &Path, id: NoteId, kind: &str) -> PathBuf {
    folder.join(file_name(id, kind))
}

fn file_name(id: NoteId, kind: &str) -> String {
    format!("{id:016x}.{kind}")
}

/// The id in a name that [`file_name`] makes, and in no other.
fn id_of(name: &str, kind: &str) -> Option<NoteId> {
    let (id, _) = name.split_once('.')?;
    let id = NoteId::from_str_radix(id, 16).ok()?;
    (file_name(id, kind) == name).then_some(id)
}
