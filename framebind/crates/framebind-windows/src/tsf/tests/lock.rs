//! `RequestLock` over a sink that calls back: a lock is granted before the request returns, the
//! one that waited after it, the app's changes after the last, and the bookkeeping is never
//! borrowed across a call of the sink.

use std::cell::{Cell, RefCell};

use framebind_core::InputKind;

use super::super::methods::{LockSteps, field_len, request_lock};
use super::super::store::TextStore;
use super::{TS_LF_READ, TS_LF_READWRITE, TS_LF_SYNC, Typist, config, typist};
use crate::tsf_map::lock::{Lock, Notices, WholeTextChange};
use crate::tsf_map::{E_INVALIDARG, S_OK};

const TS_S_ASYNC: i32 = 0x0004_0300;
const TS_E_SYNCHRONOUS: i32 = 0x8004_0208_u32.cast_signed();

#[derive(Debug, PartialEq)]
enum Seen {
    Granted(Lock),
    Notified(Notices),
}

/// What the sink's first grant runs, as a text service's edit session.
type Inside = fn(&Steps) -> i32;

/// The app's bookkeeping through the driver, as the window's state reaches it, and a sink whose
/// first grant runs `inside`.
struct Steps {
    typist: RefCell<Typist>,
    reachable: Cell<bool>,
    seen: RefCell<Vec<Seen>>,
    inside: Cell<Option<Inside>>,
}

impl LockSteps for Steps {
    fn book<R>(&self, step: impl FnOnce(&mut TextStore, usize) -> R) -> Option<R> {
        if !self.reachable.get() {
            return None;
        }
        let mut typist = self
            .typist
            .try_borrow_mut()
            .expect("the bookkeeping is free: no sink call holds it");
        Some(typist.call(|core, store| {
            let len = field_len(core, store);
            (step(store, len), false)
        }))
    }

    fn granted(&self, lock: Lock) -> i32 {
        self.seen.borrow_mut().push(Seen::Granted(lock));
        self.inside.take().map_or(0, |inside| inside(self))
    }

    fn notify(&self, notices: Notices) {
        self.seen.borrow_mut().push(Seen::Notified(notices));
    }
}

/// "abc" in the focused first field, its focus taken.
fn steps(inside: Option<Inside>) -> Steps {
    let mut typist = typist(config(InputKind::Text), "abc");
    typist.focus_first();
    let _ = typist.work();
    Steps {
        typist: RefCell::new(typist),
        reachable: Cell::new(true),
        seen: RefCell::default(),
        inside: Cell::new(inside),
    }
}

#[test]
fn a_lock_is_granted_before_the_request_returns() {
    let steps = steps(Some(|_| 0x1234));
    assert_eq!(
        request_lock(&steps, TS_LF_READ | TS_LF_SYNC),
        (S_OK, 0x1234)
    );
    assert_eq!(*steps.seen.borrow(), [Seen::Granted(Lock::Read)]);
    assert_eq!(
        steps.typist.borrow_mut().store().locks.held(),
        None,
        "released after"
    );
}

#[test]
fn an_async_write_inside_a_read_waits_for_its_end() {
    let steps = steps(Some(|steps| {
        assert_eq!(request_lock(steps, TS_LF_READWRITE), (S_OK, TS_S_ASYNC));
        assert_eq!(steps.seen.borrow().len(), 1, "not granted inside the read");
        0
    }));
    assert_eq!(request_lock(&steps, TS_LF_READ), (S_OK, 0));
    assert_eq!(
        *steps.seen.borrow(),
        [Seen::Granted(Lock::Read), Seen::Granted(Lock::ReadWrite)]
    );
}

#[test]
fn a_sync_request_inside_a_lock_is_refused() {
    let steps = steps(Some(|steps| {
        let refused = request_lock(steps, TS_LF_READWRITE | TS_LF_SYNC);
        assert_eq!(refused, (S_OK, TS_E_SYNCHRONOUS));
        0
    }));
    assert_eq!(request_lock(&steps, TS_LF_READ | TS_LF_SYNC), (S_OK, 0));
    assert_eq!(*steps.seen.borrow(), [Seen::Granted(Lock::Read)]);
}

#[test]
fn the_apps_changes_are_told_after_the_last_lock() {
    let steps = steps(Some(|steps| {
        assert_eq!(request_lock(steps, TS_LF_READWRITE), (S_OK, TS_S_ASYNC));
        0
    }));
    steps.typist.borrow_mut().set_first("hello");
    request_lock(&steps, TS_LF_READ);
    assert_eq!(
        *steps.seen.borrow(),
        [
            Seen::Granted(Lock::Read),
            Seen::Granted(Lock::ReadWrite),
            Seen::Notified(Notices {
                text: Some(WholeTextChange {
                    old_len: 3,
                    new_len: 5
                }),
                selection: true,
                layout: false
            })
        ]
    );
}

#[test]
fn an_unreachable_store_refuses_the_lock() {
    let steps = steps(None);
    steps.reachable.set(false);
    assert_eq!(
        request_lock(&steps, TS_LF_READ | TS_LF_SYNC),
        (S_OK, TS_E_SYNCHRONOUS)
    );
    assert!(steps.seen.borrow().is_empty());
}

#[test]
fn flags_that_name_no_lock_are_refused() {
    let steps = steps(None);
    assert_eq!(request_lock(&steps, 0), (E_INVALIDARG, E_INVALIDARG));
    assert_eq!(
        request_lock(&steps, TS_LF_SYNC),
        (E_INVALIDARG, E_INVALIDARG)
    );
    assert!(steps.seen.borrow().is_empty());
}
