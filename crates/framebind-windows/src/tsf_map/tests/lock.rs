//! The lock bookkeeping, and the sink calls held back while a lock is held.

use std::cell::RefCell;

use super::super::TextChange;
use super::super::lock::*;

const SYNC_READ: u32 = 0x3;
const SYNC_READ_WRITE: u32 = 0x7;
const READ: u32 = 0x2;
const READ_WRITE: u32 = 0x6;

/// The length of the text in the tests that do not look at it.
const TEXT_LEN: usize = 4;

/// One call into the text service's sink.
#[derive(Debug, PartialEq)]
enum SinkCall {
    LockGranted(Lock),
    Changed(Notices),
}

/// A store as the shell drives one: each call takes the bookkeeping's borrow for its own step
/// and gives it back before it calls the sink, whose calls come back into the store.
#[derive(Default)]
struct Store {
    book: RefCell<LockBook>,
    calls: RefCell<Vec<SinkCall>>,
}

impl Store {
    /// `RequestLock`, where the text service does `inside` while it holds the lock.
    fn request_lock(&self, flags: u32, inside: &dyn Fn(&Store, Lock)) -> LockAnswer {
        let answer = self.book.borrow_mut().request(flags);
        if let LockAnswer::Granted(first) = answer {
            let mut granted = Some(first);
            while let Some(lock) = granted {
                self.calls.borrow_mut().push(SinkCall::LockGranted(lock));
                inside(self, lock);
                granted = self.book.borrow_mut().release();
            }
            self.tell_the_sink();
        }
        answer
    }

    /// The app changed its own text or selection.
    fn app_changed(&self, change: Change) {
        self.book.borrow_mut().app_changed(change);
        self.tell_the_sink();
    }

    fn tell_the_sink(&self) {
        let notices = self.book.borrow_mut().take_notices(TEXT_LEN);
        if let Some(notices) = notices {
            assert!(
                self.book.borrow().held().is_none(),
                "a sink call while a lock is held"
            );
            self.calls.borrow_mut().push(SinkCall::Changed(notices));
        }
    }
}

const SELECTION: Notices = Notices {
    text: None,
    selection: true,
    layout: false,
};

#[test]
fn a_free_store_grants_at_once() {
    for (flags, lock) in [
        (SYNC_READ, Lock::Read),
        (READ, Lock::Read),
        (SYNC_READ_WRITE, Lock::ReadWrite),
        (READ_WRITE, Lock::ReadWrite),
    ] {
        let store = Store::default();
        let answer = store.request_lock(flags, &|store, lock| {
            assert_eq!(store.book.borrow().held(), Some(lock));
        });
        assert_eq!(answer, LockAnswer::Granted(lock));
        assert_eq!(store.book.borrow().held(), None, "released after the call");
    }
}

#[test]
fn a_sync_lock_inside_a_lock_is_refused() {
    let store = Store::default();
    store.request_lock(READ, &|store, _| {
        for flags in [SYNC_READ, SYNC_READ_WRITE] {
            let answer = store.book.borrow_mut().request(flags);
            assert_eq!(answer, LockAnswer::Refused);
        }
    });
    assert_eq!(*store.calls.borrow(), [SinkCall::LockGranted(Lock::Read)]);
}

#[test]
fn an_async_lock_in_a_lock_queues_once() {
    let store = Store::default();
    store.request_lock(READ, &|store, lock| {
        if lock == Lock::ReadWrite {
            return;
        }
        let mut book = store.book.borrow_mut();
        assert_eq!(book.request(READ_WRITE), LockAnswer::Queued);
        assert_eq!(book.request(READ_WRITE), LockAnswer::Refused, "one waits");
        assert_eq!(book.held(), Some(Lock::Read), "the first lock stands");
    });
    assert_eq!(
        *store.calls.borrow(),
        [
            SinkCall::LockGranted(Lock::Read),
            SinkCall::LockGranted(Lock::ReadWrite)
        ]
    );
    assert_eq!(store.book.borrow().held(), None);
}

#[test]
fn unknown_lock_flags_are_refused() {
    let mut book = LockBook::default();
    for flags in [0, 1, 4, 5, 8, READ | 8, u32::MAX] {
        assert_eq!(book.request(flags), LockAnswer::BadFlags);
        assert_eq!(book.held(), None);
    }
}

#[test]
fn each_lock_answer_has_its_codes() {
    let codes = |answer: LockAnswer| {
        let (call, session) = answer.result_codes();
        (call.cast_unsigned(), session.cast_unsigned())
    };
    assert_eq!(codes(LockAnswer::Queued), (0, 0x0004_0300));
    assert_eq!(codes(LockAnswer::Refused), (0, 0x8004_0208));
    assert_eq!(codes(LockAnswer::BadFlags), (0x8007_0057, 0x8007_0057));
}

#[test]
fn no_sink_call_while_a_lock_is_held() {
    let store = Store::default();
    store.request_lock(READ_WRITE, &|store, _| {
        store.app_changed(Change::Selection);
        store.app_changed(Change::Selection);
        assert_eq!(store.calls.borrow().len(), 1, "only the grant");
    });
    assert_eq!(
        *store.calls.borrow(),
        [
            SinkCall::LockGranted(Lock::ReadWrite),
            SinkCall::Changed(SELECTION)
        ]
    );
}

#[test]
fn a_queued_lock_comes_before_the_notices() {
    let store = Store::default();
    store.request_lock(READ, &|store, lock| {
        if lock == Lock::Read {
            store.book.borrow_mut().request(READ_WRITE);
            store.app_changed(Change::Layout);
        }
    });
    let layout = Notices {
        layout: true,
        ..Notices::default()
    };
    assert_eq!(
        *store.calls.borrow(),
        [
            SinkCall::LockGranted(Lock::Read),
            SinkCall::LockGranted(Lock::ReadWrite),
            SinkCall::Changed(layout)
        ]
    );
}

#[test]
fn a_change_with_no_lock_is_told_once() {
    let store = Store::default();
    store.app_changed(Change::Selection);
    store.tell_the_sink();
    assert_eq!(*store.calls.borrow(), [SinkCall::Changed(SELECTION)]);
}

#[test]
fn text_changes_merge_into_one() {
    let mut book = LockBook::default();
    book.request(READ_WRITE);
    book.app_changed(Change::Text { old_len: 5 });
    book.app_changed(Change::Text { old_len: 9 });
    book.release();
    assert!(text_notice(&mut book, 2) == Some((5, 2)));
    assert!(book.take_notices(2).is_none());
}

/// The lengths of the text notice given out for a text of `len` units.
fn text_notice(book: &mut LockBook, len: usize) -> Option<(usize, usize)> {
    let text = book.take_notices(len)?.text?;
    Some((text.old_len, text.new_len))
}

#[test]
fn a_notice_matches_the_text_at_release() {
    let mut book = LockBook::default();
    book.request(READ_WRITE);
    // The app's text goes from 5 units to 9, then the text service inserts 3 at 2.
    book.app_changed(Change::Text { old_len: 5 });
    book.service_changed(TextChange {
        start: 2,
        old_end: 2,
        new_end: 5,
    });
    assert!(book.take_notices(12).is_none(), "the lock is held");
    book.release();
    // The service knew 5 units and its own 3.
    assert!(text_notice(&mut book, 12) == Some((8, 12)));
}

#[test]
fn a_service_edit_alone_owes_no_notice() {
    let mut book = LockBook::default();
    let insert = TextChange {
        start: 0,
        old_end: 0,
        new_end: 2,
    };
    book.request(READ_WRITE);
    book.service_changed(insert);
    // An app change after it starts from the length with the edit in.
    book.release();
    assert!(book.take_notices(7).is_none());
    book.request(READ_WRITE);
    book.service_changed(insert);
    book.app_changed(Change::Text { old_len: 9 });
    book.release();
    assert!(text_notice(&mut book, 1) == Some((9, 1)));
}

#[test]
fn a_service_delete_keeps_the_length_positive() {
    // The service deletes 9 units, four of which it was not told of.
    let mut book = LockBook::default();
    book.request(READ_WRITE);
    book.app_changed(Change::Text { old_len: 5 });
    book.service_changed(TextChange {
        start: 0,
        old_end: 9,
        new_end: 0,
    });
    book.release();
    assert!(text_notice(&mut book, 0) == Some((0, 0)));
}

#[test]
fn a_service_that_always_asks_is_stopped() {
    let store = Store::default();
    let last = RefCell::new(None);
    let ask_again = |store: &Store, _: Lock| {
        *last.borrow_mut() = Some(store.book.borrow_mut().request(READ_WRITE));
    };
    for _ in 0..2 {
        store.calls.borrow_mut().clear();
        store.request_lock(READ_WRITE, &ask_again);
        // Each request outside a lock has the whole bound again.
        assert_eq!(store.calls.borrow().len(), MAX_LOCK_GRANTS_PER_REQUEST);
        assert_eq!(*last.borrow(), Some(LockAnswer::Refused));
        assert_eq!(store.book.borrow().held(), None, "the store is free");
    }
}

#[test]
fn a_read_lock_writes_nothing() {
    assert!(!Lock::Read.can_write());
    assert!(Lock::ReadWrite.can_write());
}

#[test]
fn a_text_change_prints_no_length() {
    let change = WholeTextChange {
        old_len: 5,
        new_len: 2,
    };
    assert_eq!(format!("{change:?}"), "WholeTextChange { .. }");
    let change = Change::Text { old_len: 5 };
    assert_eq!(format!("{change:?}"), "Text { .. }");
    let mut book = LockBook::default();
    book.app_changed(change);
    assert_eq!(
        format!("{book:?}"),
        "LockBook { held: None, queued: [None], .. }"
    );
}
