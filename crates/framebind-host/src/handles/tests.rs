use super::*;
use crate::testing::heap;

/// A distinct address for each `slot` of `hosts`, standing in for a boxed host.
fn address(hosts: &mut [u8], slot: usize) -> *mut () {
    std::ptr::from_mut(&mut hosts[slot]).cast()
}

/// The host `handle` names, through a [`lookup`] whose guard ends at once.
fn found(handle: i64) -> Option<*mut ()> {
    lookup(handle).map(|in_use| in_use.host())
}

/// Releases every handle in `handles`, so a test leaves the thread's table as it found it.
fn release_all(handles: &[i64]) {
    for &h in handles {
        assert!(release(h).is_some(), "handle {h} was live");
    }
}

#[test]
fn a_handle_finds_its_host_until_it_is_released() {
    let mut hosts = [0u8; 1];
    let host = address(&mut hosts, 0);
    // SAFETY: no JNI export runs on a test's thread, so no host is read as an `App`;
    // `hosts` lives to the end of the test, which releases the handle before then.
    let handle = unsafe { register(host) }.expect("room");
    assert_ne!(handle, 0, "0 means no host to Kotlin");
    assert_eq!(found(handle), Some(host));
    assert_eq!(found(handle), Some(host), "a lookup keeps it");
    assert_eq!(release(handle), Some(host));
    assert_eq!(found(handle), None, "a dead handle");
    assert_eq!(
        release(handle),
        None,
        "a second destroy finds nothing to free"
    );
}

/// A host made at the address of one already freed gets a new handle: the old handle never
/// names it.
#[test]
fn a_released_handle_never_names_a_later_host() {
    let mut hosts = [0u8; 1];
    let host = address(&mut hosts, 0);
    // SAFETY: no JNI export runs on a test's thread, so no host is read as an `App`;
    // `hosts` lives to the end of the test, which releases both handles before then.
    let first = unsafe { register(host) }.expect("room");
    assert_eq!(release(first), Some(host));
    // SAFETY: as above.
    let second = unsafe { register(host) }.expect("room");
    assert_ne!(first, second);
    assert_eq!(found(first), None);
    assert_eq!(found(second), Some(host));
    release_all(&[second]);
}

#[test]
fn zero_and_unknown_handles_find_nothing() {
    let mut hosts = [0u8; 1];
    // SAFETY: no JNI export runs on a test's thread, so no host is read as an `App`;
    // `hosts` lives to the end of the test, which releases the handle before then.
    let live = unsafe { register(address(&mut hosts, 0)) }.expect("room");
    for handle in [0, -1, i64::MIN, i64::MAX, live + 1] {
        assert_eq!(found(handle), None, "{handle}");
        assert_eq!(release(handle), None, "{handle}");
    }
    release_all(&[live]);
}

/// The table is the UI thread's own: a handle used on another thread finds no host there,
/// and that thread cannot free it.
#[test]
fn another_thread_finds_no_host() {
    let mut hosts = [0u8; 1];
    let host = address(&mut hosts, 0);
    // SAFETY: no JNI export runs on a test's thread, so no host is read as an `App`;
    // `hosts` lives to the end of the test, which releases the handle before then; the
    // other thread is joined before that.
    let handle = unsafe { register(host) }.expect("room");
    let elsewhere =
        std::thread::spawn(move || (found(handle).is_some(), release(handle).is_some()))
            .join()
            .expect("the thread ran");
    assert_eq!(elsewhere, (false, false));
    assert_eq!(found(handle), Some(host), "still live on its own thread");
    release_all(&[handle]);
}

/// Past [`MAX_LIVE_HOSTS`] a new host is refused (its pointer is the caller's to free); once
/// one is released there is room again.
#[test]
fn the_table_refuses_a_host_past_its_bound() {
    let mut hosts = [0u8; MAX_LIVE_HOSTS + 1];
    let handles: Vec<i64> = (0..MAX_LIVE_HOSTS)
        // SAFETY: no JNI export runs on a test's thread, so no host is read as an `App`;
        // `hosts` lives to the end of the test, which releases every handle before then.
        .map(|slot| unsafe { register(address(&mut hosts, slot)) }.expect("room"))
        .collect();
    // SAFETY: as above; the table refuses this one.
    assert_eq!(
        unsafe { register(address(&mut hosts, MAX_LIVE_HOSTS)) },
        None
    );
    release_all(&handles[..1]);
    // SAFETY: as above.
    let again = unsafe { register(address(&mut hosts, MAX_LIVE_HOSTS)) }.expect("room again");
    release_all(&handles[1..]);
    release_all(&[again]);
}

/// A refused destroy (another thread, or the host in use) keeps the handle live and its place
/// under [`MAX_LIVE_HOSTS`] taken; a later destroy on the right thread frees it and gives the
/// place back (`nativeDestroy`'s documented leak).
#[test]
fn a_refused_release_keeps_the_host_until_a_later_release_frees_it() {
    let mut hosts = [0u8; MAX_LIVE_HOSTS + 1];
    let handles: Vec<i64> = (0..MAX_LIVE_HOSTS)
        // SAFETY: no JNI export runs on a test's thread, so no host is read as an `App`;
        // `hosts` lives to the end of the test, which releases every handle before then.
        .map(|slot| unsafe { register(address(&mut hosts, slot)) }.expect("room"))
        .collect();
    let target = handles[0];
    let elsewhere = std::thread::spawn(move || release(target).is_some())
        .join()
        .expect("the thread ran");
    assert!(!elsewhere, "the wrong thread frees nothing");
    let in_use = lookup(target).expect("still live");
    assert_eq!(release(target), None, "an entry holds it");
    drop(in_use);
    assert_eq!(
        found(target),
        Some(address(&mut hosts, 0)),
        "the handle stays live"
    );
    let extra = address(&mut hosts, MAX_LIVE_HOSTS);
    // SAFETY: as above; the table refuses this one.
    assert_eq!(unsafe { register(extra) }, None, "its place still counts");
    assert_eq!(
        release(target),
        Some(address(&mut hosts, 0)),
        "a later destroy frees it"
    );
    // SAFETY: as above.
    let again = unsafe { register(extra) }.expect("the place is back");
    release_all(&handles[1..]);
    release_all(&[again]);
}

/// Rule 11: every JNI entry looks its host up, frames included, so a lookup touches no heap.
#[test]
fn a_lookup_allocates_nothing() {
    let mut hosts = [0u8; 1];
    let host = address(&mut hosts, 0);
    // SAFETY: no JNI export runs on a test's thread, so no host is read as an `App`;
    // `hosts` lives to the end of the test, which releases the handle before then.
    let handle = unsafe { register(host) }.expect("room");
    let mut seen = None;
    let ops = heap::ops_here(|| {
        for _ in 0..100 {
            seen = found(handle);
        }
        let _ = found(0);
    });
    assert_eq!(ops, 0);
    assert_eq!(seen, Some(host));
    release_all(&[handle]);
}

/// A host in use by a JNI entry is not found again (no second `&mut` to it) and not freed
/// (no free under a live borrow) until that entry's guard ends.
#[test]
fn a_host_in_use_is_neither_found_again_nor_released() {
    let mut hosts = [0u8; 1];
    let host = address(&mut hosts, 0);
    // SAFETY: no JNI export runs on a test's thread, so no host is read as an `App`;
    // `hosts` lives to the end of the test, which releases the handle before then.
    let handle = unsafe { register(host) }.expect("room");
    let in_use = lookup(handle).expect("live");
    assert_eq!(in_use.host(), host);
    assert!(lookup(handle).is_none(), "a nested entry finds nothing");
    assert_eq!(
        release(handle),
        None,
        "a destroy during the entry frees nothing"
    );
    assert!(is_in_use(handle), "and says why");
    drop(in_use);
    assert!(!is_in_use(handle));
    assert!(
        !is_in_use(0) && !is_in_use(handle + 1),
        "unknown handles are not in use"
    );
    assert_eq!(found(handle), Some(host), "free again once the entry ends");
    release_all(&[handle]);
}
