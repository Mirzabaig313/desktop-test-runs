//! What the text services are owed: the app's own changes of the served field, once each, after
//! the last lock; nothing of their own edits, nothing of a secret, nothing of a field left.

use framebind_core::InputKind;
use framebind_host::testing::heap;

use super::super::methods::{composition_started, set_text};
use super::super::store::StoreCalls;
use super::{TS_LF_READWRITE, config, typist};
use crate::tsf_map::lock::{Notices, WholeTextChange};

/// "abc" in the focused first field, its focus taken.
fn focused() -> super::Typist {
    let mut typist = typist(config(InputKind::Text), "abc");
    typist.focus_first();
    let _ = typist.work();
    typist
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn the_apps_own_text_change_is_owed() {
    let mut typist = focused();
    typist.set_first("hello");
    let notices = typist.work().notices.expect("owed");
    assert_eq!(
        notices.text,
        Some(WholeTextChange {
            old_len: 3,
            new_len: 5
        })
    );
    assert!(notices.selection);
    assert_eq!(typist.work().notices, None, "told once");
}

#[test]
fn two_app_changes_are_one_notice_from_the_first_length() {
    let mut typist = focused();
    typist.set_first("hello");
    typist.set_first("hello world");
    let notices = typist.work().notices.expect("owed");
    assert_eq!(
        notices.text,
        Some(WholeTextChange {
            old_len: 3,
            new_len: 11
        })
    );
}

#[test]
fn a_text_services_edit_is_owed_nothing() {
    let mut typist = focused();
    typist.locked(TS_LF_READWRITE, |typist| {
        let done = typist.call(
            |core, store| match set_text(core, store, (3, 3), &units("de")) {
                Ok((_, wanted)) => (true, wanted),
                Err(_) => (false, false),
            },
        );
        assert!(done);
    });
    assert_eq!(typist.first_text(), "abcde");
    assert_eq!(typist.work().notices, None);
}

#[test]
fn a_filtered_edit_is_owed_back_as_the_field_took_it() {
    let mut typist = typist(config(InputKind::Text), "");
    typist.focus_second();
    let _ = typist.work();
    let told = typist.locked(TS_LF_READWRITE, |typist| {
        typist.call(
            |core, store| match set_text(core, store, (5, 5), &units("axb")) {
                Ok((change, wanted)) => (Some(change.new_end), wanted),
                Err(_) => (None, false),
            },
        )
    });
    assert_eq!(
        typist.second_text(),
        "otherab",
        "the field's filter took the x out"
    );
    assert_eq!(told, Some(7), "the service is told what the field took");
    let notices = typist.work().notices.expect("the filter's change is owed");
    assert_eq!(
        notices.text,
        Some(WholeTextChange {
            old_len: 7,
            new_len: 7
        }),
        "from the length the service was told"
    );
}

#[test]
fn nothing_is_taken_while_a_lock_is_held() {
    let mut typist = focused();
    typist.set_first("hello");
    typist.set_first_config(config(InputKind::Url));
    let work = typist.locked(TS_LF_READWRITE, |typist| typist.work());
    assert!(work.is_empty(), "held for the lock's end");
    let work = typist.work();
    assert!(work.focus.is_some() && work.notices.is_some());
}

#[test]
fn a_lock_end_tells_the_changes_it_held() {
    let mut typist = focused();
    typist.set_first("hello");
    let told = typist.locked(TS_LF_READWRITE, |typist| typist.store().lock_notices(5));
    assert_eq!(told, None, "not while the lock is held");
    assert!(typist.store().lock_notices(5).is_some());
}

#[test]
fn a_secret_field_is_owed_nothing() {
    let mut typist = typist(config(InputKind::Secret { revealed: false }), "pw");
    typist.focus_first();
    let _ = typist.work();
    typist.set_first("longer secret");
    assert_eq!(
        typist.store().locks.take_notices(13),
        None,
        "no length, no selection"
    );
    assert!(typist.fixture.driver.text_work(true).is_empty(), "no place");
    assert!(typist.work().is_empty());
}

#[test]
fn a_left_fields_changes_are_dropped() {
    let mut typist = focused();
    typist.set_first("hello");
    typist.focus_second();
    let work = typist.work();
    assert!(work.focus.is_some_and(|change| change.fresh));
    assert_eq!(
        work.notices, None,
        "about a field the services no longer have"
    );
}

#[test]
fn a_move_owes_the_fields_place() {
    let mut typist = focused();
    let work = typist.fixture.driver.text_work(true);
    assert_eq!(
        work.notices,
        Some(Notices {
            text: None,
            selection: false,
            layout: true,
        })
    );
}

#[test]
fn the_apps_end_of_a_composition_ends_the_services() {
    let mut typist = focused();
    typist.locked(TS_LF_READWRITE, |typist| {
        let (ok, _) = typist.call(|core, store| {
            let started = composition_started(core, store, Some((3, 0)));
            (started, started.1)
        });
        assert!(ok);
    });
    assert!(!typist.work().end_compositions);
    // The app's own code replaces the text: its input starts again.
    typist.set_first("new");
    assert!(typist.work().end_compositions);
    assert!(!typist.store().composition.is_composing());
}

#[test]
fn taking_the_work_of_a_field_makes_no_heap_operation() {
    let mut typist = focused();
    let _serial = heap::exclusive();
    let now_ns = typist.now_ns;
    let ops = heap::ops_here(|| {
        let _ = typist.fixture.driver.input(false, now_ns);
        let _ = typist.fixture.driver.text_work(false);
    });
    assert_eq!(
        ops, 0,
        "the steps after a call and the take, with a field served"
    );
}
