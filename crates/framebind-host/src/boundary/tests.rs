use std::sync::mpsc;
use std::thread;

use crate::boundary::guard_callback;
use crate::testing::{Bomb, WAIT, heap, lines, recording_log};

#[test]
fn a_panic_inside_the_guard_returns_the_fallback() {
    let (logged, errors) = recording_log();
    let answer: i64 = guard_callback(&errors, "wnd_proc", -1, || panic!("inside the body"));
    assert_eq!(answer, -1);
    assert_eq!(lines(&logged), ["panic=wnd_proc"]);
    assert_eq!(guard_callback(&errors, "wnd_proc", -1, || 7), 7);
    assert_eq!(lines(&logged).len(), 1);
}

#[test]
fn the_guard_logs_the_entry_and_no_message() {
    let (logged, errors) = recording_log();
    let secret = String::from("hunter2 typed text");
    let answer = guard_callback(&errors, "dispatch", false, || {
        panic!("the field held {secret}")
    });
    assert!(!answer);
    assert_eq!(lines(&logged), ["panic=dispatch"]);
    assert!(lines(&logged).iter().all(|line| !line.contains("hunter2")));
}

#[test]
fn a_panic_while_dropping_the_payload_is_leaked() {
    // The guard runs on its own thread. If a second panic escaped, the thread would end without
    // sending, and the wait below would fail at once. The join handle is forgotten, since an
    // escaped payload would panic when dropped.
    let (sent, received) = mpsc::channel();
    let guarded = thread::spawn(move || {
        let (logged, errors) = recording_log();
        let answer = guard_callback(&errors, "dbus", 3_u8, || {
            std::panic::panic_any(Bomb::nested())
        });
        let _ = sent.send((answer, lines(&logged)));
    });
    std::mem::forget(guarded);
    let (answer, logged) = received
        .recv_timeout(WAIT)
        .expect("the guard let a panic out instead of returning");
    assert_eq!(answer, 3);
    assert_eq!(logged, ["panic=dbus"]);
}

#[test]
fn a_guard_without_a_panic_allocates_nothing() {
    let errors = |_: &str| {};
    let ops = heap::ops_here(|| {
        for message in 0..100_u32 {
            std::hint::black_box(guard_callback(&errors, "wnd_proc", 0, || {
                std::hint::black_box(message)
            }));
        }
    });
    assert_eq!(ops, 0);
}
