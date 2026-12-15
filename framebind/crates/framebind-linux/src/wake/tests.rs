use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// A latch whose signal counts its calls, and the count.
fn counted() -> (WakeLatch<impl Fn() + Send + Sync>, Arc<AtomicUsize>) {
    let signals = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&signals);
    let latch = WakeLatch::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    (latch, signals)
}

#[test]
fn a_wake_arranges_one_delivery() {
    let (latch, signals) = counted();
    latch.wake();
    assert_eq!(signals.load(Ordering::SeqCst), 1, "the loop is signalled");
    assert!(latch.take(), "the loop delivers once");
    assert!(!latch.take(), "and only once");
    latch.wake();
    assert_eq!(
        signals.load(Ordering::SeqCst),
        2,
        "a wake after the delivery took the last one signals again"
    );
    assert!(latch.take());
}

#[test]
fn two_wakes_before_a_delivery_make_one() {
    let (latch, signals) = counted();
    latch.wake();
    latch.wake();
    assert_eq!(signals.load(Ordering::SeqCst), 1);
    assert!(latch.take());
    assert!(!latch.take());
}

#[test]
fn the_wake_hook_signals_from_another_thread() {
    let (latch, signals) = counted();
    let latch = Arc::new(latch);
    let hook = Arc::clone(&latch);
    std::thread::spawn(move || hook.wake())
        .join()
        .expect("the waking thread ends");
    assert_eq!(signals.load(Ordering::SeqCst), 1);
    assert!(latch.take());
}
