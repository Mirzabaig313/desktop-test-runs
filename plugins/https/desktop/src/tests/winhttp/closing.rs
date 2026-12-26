//! One close of a request's handle, whoever asks for it.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::winhttp_rules::closing::Closing;

#[test]
fn the_first_who_asks_closes() {
    let closing = Closing::default();
    assert!(closing.begin());
    assert!(!closing.begin(), "while the first closes");
    closing.end();
    assert!(!closing.begin(), "after it");
}

#[test]
fn of_many_threads_one_closes() {
    let (closing, closes) = (Closing::default(), AtomicU32::new(0));
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                if closing.begin() {
                    closes.fetch_add(1, Ordering::SeqCst);
                    closing.end();
                }
            });
        }
    });
    assert_eq!(closes.load(Ordering::SeqCst), 1);
}

#[test]
fn the_other_waits_for_the_close() {
    let (closing, is_closed) = (Closing::default(), AtomicBool::new(false));
    assert!(closing.begin());
    std::thread::scope(|scope| {
        scope.spawn(|| {
            // The other's wait has every chance to end too early.
            for _ in 0..1_000 {
                std::thread::yield_now();
            }
            is_closed.store(true, Ordering::SeqCst);
            closing.end();
        });
        closing.wait();
        assert!(is_closed.load(Ordering::SeqCst));
    });
}

#[test]
fn nobody_waits_for_a_close_that_did_not_begin() {
    Closing::default().wait();
}
