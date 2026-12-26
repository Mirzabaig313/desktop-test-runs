use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;

#[test]
fn a_handle_finds_its_value_until_it_is_released() {
    let table = BridgeHandles::<u32>::new();
    let handle = table.register(Arc::new(7)).expect("room");
    assert_ne!(handle, 0, "0 means no bridge to Kotlin");
    assert_eq!(table.lookup(handle).as_deref(), Some(&7));
    assert!(table.release(handle));
    assert_eq!(table.lookup(handle), None, "a released handle");
    assert!(!table.release(handle), "a second release frees nothing");
}

#[test]
fn zero_and_unknown_handles_are_refused() {
    let table = BridgeHandles::<u32>::new();
    let handle = table.register(Arc::new(1)).expect("room");
    for bad in [0, -1, handle + 1, i64::MAX, i64::MIN] {
        assert_eq!(table.lookup(bad), None, "{bad}");
        assert!(!table.release(bad), "{bad}");
    }
    assert_eq!(
        table.lookup(handle).as_deref(),
        Some(&1),
        "the live one stays"
    );
}

#[test]
fn a_clone_taken_before_the_release_stays_usable() {
    let table = BridgeHandles::<u32>::new();
    let value = Arc::new(5);
    let handle = table.register(Arc::clone(&value)).expect("room");
    let in_use = table.lookup(handle).expect("live");
    assert!(table.release(handle));
    assert_eq!(*in_use, 5, "a call that was running keeps its value");
    assert_eq!(
        Arc::strong_count(&value),
        2,
        "the table's reference is gone"
    );
}

#[test]
fn the_table_is_bounded_and_never_reuses_a_handle() {
    let table = BridgeHandles::<usize>::new();
    let handles: Vec<i64> = (0..MAX_PLUGIN_BRIDGES)
        .map(|i| table.register(Arc::new(i)).expect("room"))
        .collect();
    assert_eq!(table.register(Arc::new(99)), None, "full");
    assert!(table.release(handles[0]));
    let again = table.register(Arc::new(100)).expect("room again");
    assert!(!handles.contains(&again), "a new handle, never an old one");
    assert_eq!(table.lookup(handles[0]), None);
}

/// Set by [`DropProbe`]: whether the table's lock was free when a value dropped.
static LOCK_FREE_AT_DROP: AtomicBool = AtomicBool::new(false);
static DROPS: AtomicUsize = AtomicUsize::new(0);
static PROBED: BridgeHandles<DropProbe> = BridgeHandles::new();

struct DropProbe;

impl Drop for DropProbe {
    fn drop(&mut self) {
        LOCK_FREE_AT_DROP.store(PROBED.lock_is_free(), Ordering::SeqCst);
        DROPS.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn a_released_or_refused_value_drops_outside_the_lock() {
    let handle = PROBED.register(Arc::new(DropProbe)).expect("room");
    assert!(PROBED.release(handle));
    assert_eq!(DROPS.load(Ordering::SeqCst), 1, "released, last reference");
    assert!(
        LOCK_FREE_AT_DROP.load(Ordering::SeqCst),
        "dropped after the guard"
    );
    let held: Vec<i64> = (0..MAX_PLUGIN_BRIDGES)
        .map(|_| PROBED.register(Arc::new(DropProbe)).expect("room"))
        .collect();
    LOCK_FREE_AT_DROP.store(false, Ordering::SeqCst);
    assert_eq!(PROBED.register(Arc::new(DropProbe)), None, "full");
    assert_eq!(DROPS.load(Ordering::SeqCst), 2, "the refused one dropped");
    assert!(LOCK_FREE_AT_DROP.load(Ordering::SeqCst), "outside the lock");
    for h in held {
        assert!(PROBED.release(h));
    }
}
