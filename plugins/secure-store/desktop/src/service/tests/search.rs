//! What the keeper says of a name, by the state of the keyring.

use framebind_plugin_secure_store::MAX_SECRETS;
use framebind_plugin_secure_store::platform::{ErrorCode, Kept, SecretKeeper};

use super::fake::Ring;
use super::{APP, found, get, put, served};

const LOCKED: ErrorCode = ErrorCode::Locked;

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_match_and_nothing_locked_is_none() {
    let (_bus, _keyring, keeper) = served(Ring::gnome());
    assert_eq!(get(&keeper, "token"), Ok(None));
    assert_eq!(keeper.delete("token"), Ok(false));
    assert_eq!(keeper.look("token"), Ok(Kept::Nothing));
    assert_eq!(keeper.clear(), Ok(()));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_match_with_a_locked_collection_is_locked() {
    let mut ring = Ring::keepassxc();
    ring.add_collection("second", true);
    ring.plant(1, APP, "token", b"kept");
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(get(&keeper, "token"), Err(LOCKED));
    assert_eq!(keeper.delete("token"), Err(LOCKED));
    // A put goes to the default collection alone.
    keyring.with(|ring| {
        ring.collections[0].is_locked = true;
        ring.collections[1].is_locked = false;
        ring.collections[1].items.clear();
    });
    assert_eq!(keeper.look("token"), Err(LOCKED));
    assert_eq!(put(&keeper, "token", b"new"), Err(LOCKED));
    assert!(keyring.with(|ring| ring.secrets().is_empty()));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_put_beside_a_locked_second_collection_is_stored() {
    let mut ring = Ring::gnome();
    ring.add_collection("second", true);
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(keeper.look("token"), Ok(Kept::Nothing));
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    assert_eq!(keyring.with(|ring| ring.secrets()), [b"new"]);
    assert_eq!(get(&keeper, "token"), found(b"new"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn with_nothing_open_nothing_is_searched() {
    let mut ring = Ring::keepassxc();
    ring.plant(0, APP, "token", b"kept");
    ring.lock_all(true);
    let (_bus, keyring, keeper) = served(ring);
    for has_collection in [true, false] {
        if !has_collection {
            keyring.with(|ring| {
                ring.collections.clear();
                ring.default = None;
            });
        }
        assert_eq!(get(&keeper, "token"), Err(LOCKED));
        assert_eq!(keeper.delete("token"), Err(LOCKED));
        assert_eq!(keeper.look("token"), Err(LOCKED));
        assert_eq!(put(&keeper, "token", b"new"), Err(LOCKED));
        assert_eq!(keeper.clear(), Err(LOCKED));
    }
    keyring.with(|ring| {
        assert_eq!(ring.count("SearchItems"), 0);
        assert_eq!(ring.shown.len(), 0, "no window");
    });
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn clear_beside_a_locked_collection_says_so() {
    let mut ring = Ring::gnome();
    ring.add_collection("second", true);
    ring.plant(0, APP, "one", b"1");
    ring.plant(0, "org.example.other", "one", b"2");
    ring.plant(1, APP, "two", b"3");
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(keeper.clear(), Err(LOCKED));
    let left = keyring.with(|ring| ring.secrets());
    assert_eq!(left, [b"2", b"3"], "what is open is deleted");
    keyring.with(|ring| ring.lock_all(false));
    assert_eq!(keeper.clear(), Ok(()));
    assert_eq!(keyring.with(|ring| ring.secrets()), [b"2"]);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn one_open_and_one_locked_match_is_locked() {
    let mut ring = Ring::gnome();
    ring.add_collection("second", true);
    ring.plant(0, APP, "token", b"older");
    ring.plant(1, APP, "token", b"newer");
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(get(&keeper, "token"), Err(LOCKED));
    assert_eq!(keeper.delete("token"), Err(LOCKED));
    assert_eq!(keeper.look("token"), Err(LOCKED));
    assert_eq!(put(&keeper, "token", b"new"), Err(LOCKED));
    assert_eq!(keyring.with(|ring| ring.secrets()).len(), 2);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn the_newest_of_two_open_matches_wins() {
    let mut ring = Ring::gnome();
    ring.add_collection("second", false);
    ring.plant(1, APP, "token", b"older");
    ring.clock += 1;
    ring.plant(0, APP, "token", b"newer");
    ring.clock -= 1;
    ring.plant(1, APP, "token", b"old");
    let (_bus, _keyring, keeper) = served(ring);
    assert_eq!(get(&keeper, "token"), found(b"newer"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn two_equally_new_different_matches_are_corrupt() {
    let mut ring = Ring::gnome();
    let first = ring.plant(0, APP, "token", b"one");
    ring.plant(0, APP, "token", b"two");
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(get(&keeper, "token"), Err(ErrorCode::Corrupt));
    keyring.with(|ring| ring.change(&first, |item| item.secret = b"two".to_vec()));
    assert_eq!(get(&keeper, "token"), found(b"two"), "the same bytes");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn another_apps_item_is_not_found() {
    let mut ring = Ring::gnome();
    ring.plant(0, "org.example.other", "token", b"theirs");
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(get(&keeper, "token"), Ok(None));
    assert_eq!(keeper.count(), Ok(0));
    assert_eq!(put(&keeper, "token", b"ours"), Ok(()));
    assert_eq!(keeper.delete("token"), Ok(true));
    assert_eq!(keeper.clear(), Ok(()));
    assert_eq!(keyring.with(|ring| ring.secrets()), [b"theirs"]);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn ids_in_another_case_are_one_app() {
    let (bus, keyring, keeper) = served(Ring::gnome());
    let id = super::app("ORG.Example.App");
    let other = super::ServiceKeeper::over(id, &super::link(&bus), super::PATIENT);
    assert_eq!(put(&other, "token", b"one"), Ok(()));
    assert_eq!(get(&keeper, "token"), found(b"one"));
    let is_lower = keyring.with(|ring| ring.items().all(|item| item.attributes["app"] == APP));
    assert!(is_lower);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_item_outside_the_default_collection_is_used() {
    let mut ring = Ring::gnome();
    ring.add_collection("second", false);
    ring.plant(1, APP, "token", b"old");
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(get(&keeper, "token"), found(b"old"));
    // Also while the default one is locked.
    keyring.with(|ring| ring.collections[0].is_locked = true);
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    let secrets = keyring.with(|ring| ring.secrets());
    assert_eq!(secrets, [b"new"], "written where it is");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_name_with_two_items_counts_once() {
    let mut ring = Ring::gnome();
    ring.plant(0, "org.example.other", "token", b"theirs");
    for number in 0..MAX_SECRETS - 1 {
        ring.plant(0, APP, &format!("name-{number}"), b"x");
    }
    ring.plant(0, APP, "name-0", b"x");
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(keeper.count(), Ok(MAX_SECRETS - 1));
    keyring.with(|ring| ring.plant(0, APP, "name-new", b"x"));
    assert_eq!(keeper.count(), Ok(MAX_SECRETS));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_collection_deleted_meanwhile_is_left_out() {
    let mut ring = Ring::gnome();
    ring.add_collection("second", true);
    ring.plant(0, APP, "token", b"kept");
    ring.behind("Get", |ring| ring.collections.truncate(1));
    let (_bus, _keyring, keeper) = served(ring);
    assert_eq!(get(&keeper, "token"), found(b"kept"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_lock_behind_the_first_look_is_seen() {
    // KeePassXC's database locks once the keeper has read that it is open, or its tab closes.
    for closes in [false, true] {
        let race = move |ring: &mut Ring| {
            ring.ahead_of("SearchItems", move |ring| {
                if closes {
                    ring.collections.remove(1);
                } else {
                    ring.collections[1].is_locked = true;
                }
            });
        };
        let mut ring = Ring::keepassxc();
        ring.add_collection("second", false);
        ring.plant(1, APP, "token", b"kept");
        let kept = ring.collections.clone();
        let (_bus, keyring, keeper) = served(ring);
        let again = || {
            keyring.with(|ring| {
                ring.collections.clone_from(&kept);
                race(ring);
            });
        };
        again();
        assert_eq!(get(&keeper, "token"), Err(LOCKED));
        again();
        assert_eq!(keeper.delete("token"), Err(LOCKED));
        again();
        assert_eq!(keeper.clear(), Err(LOCKED));
        // The default collection locks: a put has nowhere to go.
        keyring.with(|ring| {
            ring.collections.clone_from(&kept);
            ring.ahead_of("SearchItems", |ring| ring.collections[0].is_locked = true);
        });
        assert_eq!(keeper.look("another"), Err(LOCKED));
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_empty_item_beside_a_locked_database_is_locked() {
    let mut ring = Ring::keepassxc();
    ring.add_collection("second", true);
    ring.plant(1, APP, "token", b"kept");
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(get(&keeper, "token"), Err(LOCKED));
    // KeePassXC takes no reference, and leaves an item without a secret in the open database.
    let refused = put(&keeper, "token", b"{REF:P@I:46C9}");
    assert_eq!(refused, Err(ErrorCode::Refused));
    assert_eq!(get(&keeper, "token"), Err(LOCKED), "never none");
    // The same when the tab of the default database is closed.
    let second = keyring.with(|ring| {
        ring.default = None;
        ring.collections.remove(1)
    });
    assert_eq!(get(&keeper, "token"), Err(LOCKED), "never none");
    keyring.with(|ring| {
        ring.default = Some(ring.collections[0].path.clone());
        ring.clock += 1;
        ring.collections.push(second);
        ring.lock_all(false);
    });
    assert_eq!(get(&keeper, "token"), found(b"kept"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_default_collection_hides_what_was_there() {
    // GNOME Keyring does not show a file that it cannot read, and still has `session`.
    let mut ring = Ring::gnome();
    ring.collections.clear();
    ring.default = None;
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(get(&keeper, "token"), Err(LOCKED));
    assert_eq!(keeper.delete("token"), Err(LOCKED));
    assert_eq!(keeper.clear(), Err(LOCKED));
    assert_eq!(keeper.look("token"), Err(LOCKED));
    // An item in another collection is still found.
    keyring.with(|ring| {
        ring.add_collection("second", false);
        ring.plant(0, APP, "token", b"kept");
    });
    assert_eq!(get(&keeper, "token"), found(b"kept"));
    assert_eq!(keeper.clear(), Err(LOCKED), "there can be more");
    assert_eq!(keyring.with(|ring| ring.items().count()), 0);
}
