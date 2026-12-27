//! Opens of one file at the same moment, each at the point the test holds it at.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use super::*;
use crate::format::Value;
use crate::test_support::{HANG, TemporaryFolder};

fn file_in(folder: &Path) -> SettingsFile {
    SettingsFile::new(folder, "app").expect("a good name")
}

fn read(file: &SettingsFile) -> Result<Loaded, SettingsError> {
    file.read().map(Loaded::Saved)
}

fn state(found: Result<Found, SettingsError>) -> Arc<Shared> {
    match found {
        Ok(Found::Live(shared) | Found::New(shared)) => shared,
        Err(error) => panic!("the open fails: {error}"),
    }
}

fn number(shared: &Shared) -> Option<i64> {
    shared.value("n", |value| match value {
        Value::I64(number) => Some(*number),
        _ => None,
    })
}

fn set_number(shared: &Arc<Shared>, number: i64) {
    let changed = shared.change(|entries| entries.set("n", Value::I64(number)));
    changed.expect("room");
    let saver = shared.seams.savers.lock().expect("no panic").pop();
    let saver = saver.expect("a saver");
    crate::test_support::within("the saver", move || saver.join()).expect("no panic");
}

/// An open on a thread of its own that has read its file and waits before it goes on.
struct HeldOpen {
    reads: Arc<AtomicUsize>,
    lets_go: Sender<()>,
    opened: Receiver<Arc<Shared>>,
}

fn hold_open(folder: &Path) -> HeldOpen {
    let file = file_in(folder);
    let reads = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&reads);
    let (reached, hears) = channel();
    let (lets_go, waits) = channel::<()>();
    let (answers, opened) = channel();
    thread::spawn(move || {
        let found = open(file, |file| {
            let loaded = read(file);
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                let _ = reached.send(());
                waits.recv_timeout(HANG).expect("the test lets it go");
            }
            loaded
        });
        let _ = answers.send(state(found));
    });
    hears.recv_timeout(HANG).expect("the open reads");
    HeldOpen {
        reads,
        lets_go,
        opened,
    }
}

impl HeldOpen {
    fn finish(&self) -> Arc<Shared> {
        self.lets_go.send(()).expect("the open waits");
        self.opened.recv_timeout(HANG).expect("the open ends")
    }
}

#[test]
fn two_opens_at_once_give_one_state() {
    let folder = TemporaryFolder::new();
    let slow = hold_open(&folder);
    // It would wait for ever here if the lock were held over the read.
    let fast = state(open(file_in(&folder), read));
    set_number(&fast, 1);
    let slow = slow.finish();
    assert!(Arc::ptr_eq(&slow, &fast));
    assert_eq!(number(&slow), Some(1));
}

#[test]
fn an_old_read_is_read_again() {
    let folder = TemporaryFolder::new();
    let slow = hold_open(&folder);
    let fast = state(open(file_in(&folder), read));
    set_number(&fast, 1);
    drop(fast);
    let shared = slow.finish();
    assert_eq!(number(&shared), Some(1), "what was saved in between");
    assert_eq!(slow.reads.load(Ordering::SeqCst), 2);
}

#[test]
fn a_file_that_is_open_is_not_read() {
    let folder = TemporaryFolder::new();
    let first = state(open(file_in(&folder), read));
    let second = open(file_in(&folder), |_| panic!("it is open already"));
    assert!(matches!(second, Ok(Found::Live(shared)) if Arc::ptr_eq(&shared, &first)));
    let other = SettingsFile::new(&folder, "other").expect("a good name");
    assert!(matches!(open(other, read), Ok(Found::New(_))));
}

#[test]
fn an_open_gives_up_after_its_tries() {
    let folder = TemporaryFolder::new();
    let reads = AtomicUsize::new(0);
    let found = open(file_in(&folder), |file| {
        reads.fetch_add(1, Ordering::SeqCst);
        // Another open comes and goes during each read.
        drop(state(open(file_in(&folder), read)));
        read(file)
    });
    assert!(matches!(found, Err(SettingsError::Io)));
    assert_eq!(reads.load(Ordering::SeqCst), MAX_OPEN_TRIES);
}

#[test]
fn an_ended_file_leaves_the_map() {
    let folder = TemporaryFolder::new();
    let path = file_in(&folder).resolved_path();
    let shared = state(open(file_in(&folder), read));
    assert!(lock().contains_key(&path));
    drop(shared);
    let elsewhere = TemporaryFolder::new();
    let _other = state(open(file_in(&elsewhere), read));
    assert!(!lock().contains_key(&path));

    let refused = open(file_in(&folder), |_| Err(SettingsError::Corrupt));
    assert!(matches!(refused, Err(SettingsError::Corrupt)));
    assert!(!lock().contains_key(&path), "a refused file leaves nothing");
}
