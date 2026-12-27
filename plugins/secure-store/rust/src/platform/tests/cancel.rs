//! `UnlockCancel` by itself: when its hook runs, and when it drops unrun.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::platform::UnlockCancel;

/// A hook that counts its runs.
fn counting(runs: &Arc<AtomicUsize>) -> impl FnOnce() + Send + 'static {
    let runs = Arc::clone(runs);
    move || {
        runs.fetch_add(1, Ordering::SeqCst);
    }
}

fn count(runs: &Arc<AtomicUsize>) -> usize {
    runs.load(Ordering::SeqCst)
}

#[test]
fn a_hook_runs_once() {
    let runs = Arc::default();
    let cancel = UnlockCancel::new();
    cancel.on_cancel(counting(&runs));
    assert_eq!((count(&runs), cancel.is_cancelled()), (0, false));
    cancel.clone().cancel();
    cancel.cancel();
    assert_eq!((count(&runs), cancel.is_cancelled()), (1, true));
}

#[test]
fn a_late_hook_runs_at_once() {
    let runs = Arc::default();
    let cancel = UnlockCancel::new();
    cancel.cancel();
    cancel.on_cancel(counting(&runs));
    assert_eq!(count(&runs), 1);
}

#[test]
fn a_newer_hook_replaces_the_older() {
    let (old, new) = (Arc::default(), Arc::default());
    let cancel = UnlockCancel::new();
    cancel.on_cancel(counting(&old));
    cancel.on_cancel(counting(&new));
    cancel.cancel();
    assert_eq!((count(&old), count(&new)), (0, 1));
}

#[test]
fn an_ended_unlock_runs_no_hook() {
    let runs = Arc::default();
    let cancel = UnlockCancel::new();
    cancel.on_cancel(counting(&runs));
    cancel.end();
    assert_eq!(Arc::strong_count(&runs), 1, "the hook dropped");
    cancel.cancel();
    cancel.on_cancel(counting(&runs));
    assert_eq!((count(&runs), cancel.is_cancelled()), (0, false));
    assert_eq!(Arc::strong_count(&runs), 1);
}

#[test]
fn a_hook_may_use_its_cancel() {
    let cancel = UnlockCancel::new();
    let same = cancel.clone();
    let seen = Arc::new(AtomicUsize::new(0));
    let sees = Arc::clone(&seen);
    cancel.on_cancel(move || sees.store(usize::from(same.is_cancelled()), Ordering::SeqCst));
    cancel.cancel();
    assert_eq!(count(&seen), 1, "no lock is held while it runs");
    assert_eq!(format!("{cancel:?}"), "UnlockCancel { cancelled: true }");
}
