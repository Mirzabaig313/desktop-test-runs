use std::sync::atomic::{AtomicBool, Ordering};

use super::seam::{self, Event, PortGuard};
use super::*;
use crate::EditBuffer;

/// A page lock that writes each call to the thread's log, and refuses when told to.
struct Recorder {
    refuse: AtomicBool,
}

impl PageLock for Recorder {
    fn lock(&self, start: usize, len: usize) -> bool {
        seam::record(Event::Lock { start, len });
        !self.refuse.load(Ordering::Relaxed)
    }

    fn unlock(&self, start: usize, len: usize) {
        seam::record(Event::Unlock { start, len });
    }
}

/// This thread's page lock for the test, accepting or refusing every request.
fn port(refuse: bool) -> PortGuard {
    let recorder: &'static Recorder = Box::leak(Box::new(Recorder {
        refuse: AtomicBool::new(refuse),
    }));
    seam::use_port(recorder)
}

fn start_of(b: &EditBuffer) -> usize {
    b.text().as_ptr() as usize
}

/// The range of the one `Lock` event in `events`, which must be the only one.
fn only_lock(events: &[Event]) -> (usize, usize) {
    let [Event::Lock { start, len }] = events else {
        panic!("expected one lock, got {events:?}");
    };
    (*start, *len)
}

#[test]
fn a_secret_buffer_locks_its_bytes_when_it_first_grows() {
    let _port = port(false);
    let mut b = EditBuffer::new_secret();
    assert!(seam::take_events().is_empty(), "no allocation, no lock");
    b.insert("pw");
    let (start, len) = only_lock(&seam::take_events());
    assert_eq!(start, start_of(&b), "the lock is on the text's allocation");
    assert!(len >= 2, "the whole capacity is locked, not the length");
    assert_eq!(locked_memory(), LockedMemory::Locked);
}

#[test]
fn regrowth_locks_the_new_block_and_unlocks_the_old_after_its_wipe() {
    let _port = port(false);
    let mut b = EditBuffer::new_secret();
    b.insert("a");
    let (old, old_len) = only_lock(&seam::take_events());
    b.insert("bcdefghijklmnop");
    let events = seam::take_events();
    let [
        Event::Lock {
            start: new,
            len: new_len,
        },
        Event::Wipe {
            start: wiped,
            len: wiped_len,
        },
        Event::Unlock {
            start: freed,
            len: freed_len,
        },
    ] = events[..]
    else {
        panic!("expected lock, wipe, unlock, got {events:?}");
    };
    assert_eq!(new, start_of(&b));
    assert_ne!(new, old, "the old block was still allocated");
    assert!(new_len >= 16);
    assert_eq!((wiped, wiped_len), (old, old_len), "the old block is wiped");
    assert_eq!((freed, freed_len), (old, old_len), "and then unlocked");
}

#[test]
fn drop_wipes_then_unlocks() {
    let _port = port(false);
    let mut b = EditBuffer::new_secret();
    b.insert("hunter2");
    let (start, len) = only_lock(&seam::take_events());
    drop(b);
    assert_eq!(
        seam::take_events(),
        [Event::Wipe { start, len }, Event::Unlock { start, len }]
    );
}

#[test]
fn a_refused_lock_reads_partial_and_the_buffer_works() {
    let _port = port(true);
    let mut b = EditBuffer::new_secret();
    b.insert("hunter2");
    assert_eq!(b.text(), "hunter2");
    assert_eq!(locked_memory(), LockedMemory::Partial);
    b.insert("!");
    assert_eq!(b.text(), "hunter2!", "it grows and edits unlocked");
    seam::take_events();
    drop(b);
    let events = seam::take_events();
    assert!(
        events.iter().all(|e| !matches!(e, Event::Unlock { .. })),
        "a block that was never locked is not unlocked: {events:?}"
    );
    assert_eq!(
        locked_memory(),
        LockedMemory::Locked,
        "no refused block lives"
    );
}

#[test]
fn no_port_reads_not_available() {
    seam::take_events();
    let mut b = EditBuffer::new_secret();
    b.insert("hunter2");
    b.insert("and a longer text to make it grow");
    assert_eq!(locked_memory(), LockedMemory::NotAvailable);
    drop(b);
    let events = seam::take_events();
    assert!(
        events.iter().all(|e| matches!(e, Event::Wipe { .. })),
        "the wipes still run: {events:?}"
    );
}

#[test]
fn a_plain_buffer_never_calls_the_port() {
    let _port = port(false);
    let mut b = EditBuffer::new("abc");
    b.insert("def");
    b.set_text("a much longer text than the first, to make it grow");
    b.collapse_line_breaks();
    let copy = b.clone();
    drop((b, copy));
    assert!(seam::take_events().is_empty());
}

#[test]
fn make_secret_locks() {
    let _port = port(false);
    let mut b = EditBuffer::new("hunter2");
    let plain = start_of(&b);
    b.make_secret();
    let events = seam::take_events();
    let [Event::Lock { start, len }, Event::Wipe { start: wiped, .. }] = events[..] else {
        panic!("expected lock, then the old text's wipe, got {events:?}");
    };
    assert_eq!(start, start_of(&b));
    assert!(len >= 7);
    assert_eq!(
        wiped, plain,
        "the plain text is wiped, and was never locked"
    );
}

#[test]
fn a_secret_clone_locks_its_own_block() {
    let _port = port(false);
    let mut b = EditBuffer::new_secret();
    b.insert("hunter2");
    seam::take_events();
    let copy = b.clone();
    let (start, _) = only_lock(&seam::take_events());
    assert_eq!(start, start_of(&copy));
    assert_ne!(start, start_of(&b));
    drop(copy);
    let events = seam::take_events();
    assert!(matches!(
        events[..],
        [Event::Wipe { .. }, Event::Unlock { .. }]
    ));
}

#[test]
fn collapsing_line_breaks_moves_the_lock() {
    let _port = port(false);
    let mut b = EditBuffer::new_secret();
    b.insert("ab\ncd");
    let (old, old_len) = only_lock(&seam::take_events());
    b.collapse_line_breaks();
    let events = seam::take_events();
    let [
        Event::Lock { start: new, .. },
        Event::Wipe { start: wiped, .. },
        Event::Unlock {
            start: freed,
            len: freed_len,
        },
    ] = events[..]
    else {
        panic!("expected lock, wipe, unlock, got {events:?}");
    };
    assert_eq!(new, start_of(&b));
    assert_eq!((wiped, freed, freed_len), (old, old, old_len));
}

#[test]
fn an_edit_within_capacity_calls_nothing() {
    let _port = port(false);
    let mut b = EditBuffer::new_secret();
    b.insert("hunter2");
    seam::take_events();
    b.backspace();
    b.insert("7");
    assert!(seam::take_events().is_empty());
}

#[test]
fn the_process_lock_installs_once() {
    static FIRST: Recorder = Recorder {
        refuse: AtomicBool::new(false),
    };
    static SECOND: Recorder = Recorder {
        refuse: AtomicBool::new(false),
    };
    assert!(install_page_lock(&FIRST));
    assert!(!install_page_lock(&SECOND), "the first stays");
}

#[test]
fn every_lock_is_taken_before_the_secret_is_copied_in() {
    let _port = port(false);
    seam::take_lock_targets();
    let mut b = EditBuffer::new("hunter2\r\nsecond line");
    b.make_secret();
    b.insert(" and a longer text to make the buffer grow into a new block");
    b.collapse_line_breaks();
    let copy = b.clone();
    assert_eq!(
        seam::take_lock_targets(),
        [0; 4],
        "make_secret, regrowth, collapse and clone each lock an empty String"
    );
    drop(copy);
}
