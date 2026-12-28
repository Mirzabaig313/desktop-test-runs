use super::*;
use crate::testing::heap;

/// Stands in for a boxed host.
fn address(hosts: &mut [u8], slot: usize) -> *mut () {
    std::ptr::from_mut(&mut hosts[slot]).cast()
}

/// Registers `hosts[slot]`. The test releases the handle before `hosts` drops.
fn registered(hosts: &mut [u8], slot: usize) -> Option<i64> {
    // SAFETY: no entry point runs on a test's thread, so no host is cast to a type, and `hosts`
    // outlives the handle.
    unsafe { register(address(hosts, slot)) }
}

fn found(handle: i64) -> Option<*mut ()> {
    lookup(handle).map(|in_use| in_use.host())
}

fn release_all(handles: &[i64]) {
    for &h in handles {
        assert!(release(h).is_some(), "handle {h} was live");
    }
}

#[test]
fn a_handle_finds_its_host_until_it_is_released() {
    let mut hosts = [0u8; 1];
    let host = address(&mut hosts, 0);
    let handle = registered(&mut hosts, 0).expect("room");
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

#[test]
fn a_released_handle_never_names_a_later_host() {
    let mut hosts = [0u8; 1];
    let host = address(&mut hosts, 0);
    let first = registered(&mut hosts, 0).expect("room");
    assert_eq!(release(first), Some(host));
    let second = registered(&mut hosts, 0).expect("room");
    assert_ne!(first, second);
    assert_eq!(found(first), None);
    assert_eq!(found(second), Some(host));
    release_all(&[second]);
}

#[test]
fn zero_and_unknown_handles_find_nothing() {
    let mut hosts = [0u8; 1];
    let live = registered(&mut hosts, 0).expect("room");
    for handle in [0, -1, i64::MIN, i64::MAX, live + 1] {
        assert_eq!(found(handle), None, "{handle}");
        assert_eq!(release(handle), None, "{handle}");
    }
    release_all(&[live]);
}

#[test]
fn another_thread_finds_no_host() {
    let mut hosts = [0u8; 1];
    let host = address(&mut hosts, 0);
    let handle = registered(&mut hosts, 0).expect("room");
    let elsewhere =
        std::thread::spawn(move || (found(handle).is_some(), release(handle).is_some()))
            .join()
            .expect("the thread ran");
    assert_eq!(elsewhere, (false, false));
    assert_eq!(found(handle), Some(host), "still live on its own thread");
    release_all(&[handle]);
}

#[test]
fn the_table_refuses_a_host_past_its_bound() {
    let mut hosts = [0u8; MAX_LIVE_HOSTS + 1];
    let handles: Vec<i64> = (0..MAX_LIVE_HOSTS)
        .map(|slot| registered(&mut hosts, slot).expect("room"))
        .collect();
    assert_eq!(registered(&mut hosts, MAX_LIVE_HOSTS), None);
    release_all(&handles[..1]);
    let again = registered(&mut hosts, MAX_LIVE_HOSTS).expect("room again");
    release_all(&handles[1..]);
    release_all(&[again]);
}

#[test]
fn a_refused_release_keeps_the_host_until_a_later_release_frees_it() {
    let mut hosts = [0u8; MAX_LIVE_HOSTS + 1];
    let handles: Vec<i64> = (0..MAX_LIVE_HOSTS)
        .map(|slot| registered(&mut hosts, slot).expect("room"))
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
    assert_eq!(
        registered(&mut hosts, MAX_LIVE_HOSTS),
        None,
        "its place still counts"
    );
    assert_eq!(
        release(target),
        Some(address(&mut hosts, 0)),
        "a later destroy frees it"
    );
    let again = registered(&mut hosts, MAX_LIVE_HOSTS).expect("the place is back");
    release_all(&handles[1..]);
    release_all(&[again]);
}

#[test]
fn a_lookup_allocates_nothing() {
    let mut hosts = [0u8; 1];
    let host = address(&mut hosts, 0);
    let handle = registered(&mut hosts, 0).expect("room");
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

#[test]
fn a_host_in_use_is_neither_found_again_nor_released() {
    let mut hosts = [0u8; 1];
    let host = address(&mut hosts, 0);
    let handle = registered(&mut hosts, 0).expect("room");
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
