//! What a source is told of its pick's cancel.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::platform::PickCancel;

/// A counter, and a hook that adds one to it.
fn counted() -> (Arc<AtomicUsize>, impl FnOnce() + Send + 'static) {
    let runs = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&runs);
    (runs, move || {
        counter.fetch_add(1, Ordering::SeqCst);
    })
}

#[test]
fn a_cancel_runs_its_hook_once() {
    let cancel = PickCancel::new();
    let (runs, hook) = counted();
    cancel.on_cancel(hook);
    assert!(!cancel.is_cancelled());
    assert_eq!(runs.load(Ordering::SeqCst), 0);
    cancel.cancel();
    cancel.cancel();
    assert!(cancel.is_cancelled());
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[test]
fn a_late_hook_runs_at_once() {
    let cancel = PickCancel::new();
    cancel.cancel();
    let (runs, hook) = counted();
    cancel.on_cancel(hook);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[test]
fn a_new_hook_replaces_the_old_one() {
    let cancel = PickCancel::new();
    let (old_runs, old) = counted();
    let (new_runs, new) = counted();
    cancel.on_cancel(old);
    cancel.on_cancel(new);
    cancel.cancel();
    assert_eq!(old_runs.load(Ordering::SeqCst), 0);
    assert_eq!(new_runs.load(Ordering::SeqCst), 1);
}

#[test]
fn an_ended_pick_drops_its_hook() {
    let cancel = PickCancel::new();
    let (runs, hook) = counted();
    // The hook holds a clone of its own cancel, which would keep both alive.
    let inner = cancel.clone();
    cancel.on_cancel(move || {
        drop(inner);
        hook();
    });
    cancel.end();
    assert_eq!(Arc::strong_count(&runs), 1, "the hook is dropped");
    cancel.cancel();
    assert!(!cancel.is_cancelled());
    let (late_runs, late) = counted();
    cancel.on_cancel(late);
    assert_eq!(Arc::strong_count(&late_runs), 1, "a late hook is dropped");
    assert_eq!(runs.load(Ordering::SeqCst), 0);
    assert_eq!(late_runs.load(Ordering::SeqCst), 0);
}
