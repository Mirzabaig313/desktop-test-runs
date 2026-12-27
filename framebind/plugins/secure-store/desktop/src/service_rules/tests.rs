//! Each row of the search table, the order of two items, and what a secret may be.

use std::cmp::Ordering;

use framebind_plugin_secure_store::MAX_SECRET_BYTES;
use framebind_test::free_spy::watch;

use super::{
    CONTENT_TYPE, MAX_SEARCH_MATCHES, NoSecret, Standing, by_age, is_within_the_cap, read_secret,
    standing,
};

#[test]
fn each_row_of_the_search_table_holds() {
    let rows = [
        (0, 0, false, Standing::Nothing),
        (0, 0, true, Standing::MaybeLocked),
        (0, 1, false, Standing::Locked),
        (0, 2, true, Standing::Locked),
        (1, 0, false, Standing::Open),
        (1, 0, true, Standing::Open),
        (1, 1, false, Standing::Locked),
        (3, 1, true, Standing::Locked),
        (3, 0, false, Standing::Open),
    ];
    for (open, locked, has_locked, expected) in rows {
        let found = standing(open, locked, has_locked);
        assert_eq!(
            found, expected,
            "{open} open, {locked} locked, {has_locked}"
        );
    }
}

#[test]
fn open_and_locked_items_share_the_cap() {
    assert!(is_within_the_cap(MAX_SEARCH_MATCHES - 1, 1));
    assert!(!is_within_the_cap(MAX_SEARCH_MATCHES, 1));
    assert!(!is_within_the_cap(1, usize::MAX));
}

#[test]
fn an_item_is_older_by_time_then_path() {
    assert_eq!(by_age((1, "/b"), (2, "/a")), Ordering::Less);
    assert_eq!(by_age((2, "/a"), (2, "/b")), Ordering::Less);
    assert_eq!(by_age((2, "/a"), (2, "/a")), Ordering::Equal);
}

#[test]
fn a_secret_is_read_within_its_bounds() {
    let largest = vec![7; MAX_SECRET_BYTES];
    let read = read_secret(&[], &largest, CONTENT_TYPE).ok();
    assert!(read.is_some_and(|secret| secret.expose() == largest));
    let too_large = vec![7; MAX_SECRET_BYTES + 1];
    assert_eq!(
        read_secret(&[], &too_large, CONTENT_TYPE).err(),
        Some(NoSecret::Damaged)
    );
    assert_eq!(
        read_secret(&[], &[], CONTENT_TYPE).err(),
        Some(NoSecret::Empty)
    );
}

#[test]
fn no_bytes_of_another_type_were_never_written() {
    for content_type in ["text/plain", "", "text/plain; charset=utf8"] {
        let read = read_secret(&[], &[], content_type);
        assert_eq!(read.err(), Some(NoSecret::NeverWritten), "{content_type}");
        assert!(read_secret(&[], b"x", content_type).is_ok(), "a hand's own");
    }
}

#[test]
fn a_secret_sent_another_way_is_damaged() {
    assert_eq!(
        read_secret(&[1], b"x", CONTENT_TYPE).err(),
        Some(NoSecret::Damaged)
    );
}

#[test]
fn a_secret_that_was_read_is_wiped() {
    const MARKER: &str = "marker-of-a-read-secret";
    let (is_read, freed) = watch(MARKER, || {
        read_secret(&[], MARKER.as_bytes(), CONTENT_TYPE).is_ok()
    });
    assert!(is_read);
    assert_eq!(freed, 0, "no block is freed with the secret in it");
    let (_, freed) = watch(MARKER, || drop(MARKER.as_bytes().to_vec()));
    assert_eq!(freed, 1, "the watch sees a block that is not wiped");
}
