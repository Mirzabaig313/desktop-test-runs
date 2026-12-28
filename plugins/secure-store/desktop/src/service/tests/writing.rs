//! What a put and a delete leave in the keyring, also beside another program.

use framebind_plugin_secure_store::MAX_SECRET_BYTES;
use framebind_plugin_secure_store::platform::{ErrorCode, SecretKeeper};

use super::fake::{Ring, Wrong};
use super::{APP, found, get, keeper, put, served};

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn what_is_put_is_read_back() {
    for ring in [Ring::gnome(), Ring::kwallet(), Ring::keepassxc()] {
        let (_bus, _keyring, keeper) = served(ring);
        let every_byte: Vec<u8> = (0..=255).collect();
        let largest = vec![0xff; MAX_SECRET_BYTES];
        for bytes in [&every_byte[..], &largest, b"\0"] {
            assert_eq!(put(&keeper, "token", bytes), Ok(()));
            assert_eq!(get(&keeper, "token"), found(bytes));
        }
        assert_eq!(keeper.delete("token"), Ok(true));
        assert_eq!(get(&keeper, "token"), Ok(None));
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn the_secret_is_in_its_field_alone() {
    let (_bus, keyring, keeper) = served(Ring::gnome());
    assert_eq!(put(&keeper, "token", b"hidden"), Ok(()));
    keyring.with(|ring| {
        let item = ring.items().next().expect("it is stored");
        let attributes: Vec<_> = item.attributes.iter().collect();
        let expected = [
            ("app", APP),
            ("name", "token"),
            ("xdg:schema", "framebind.secure_store"),
        ];
        let expected = expected.map(|(key, value)| (key.to_owned(), value.to_owned()));
        assert_eq!(
            attributes,
            expected.each_ref().map(|(key, value)| (key, value))
        );
        assert_eq!(item.label, "token (org.example.app)");
    });
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn the_content_type_is_never_text() {
    let (_bus, keyring, keeper) = served(Ring::kwallet());
    for bytes in [b"\xff\xfe", b"\x80\x00"] {
        assert_eq!(put(&keeper, "token", bytes), Ok(()));
        keyring.with(|ring| {
            assert_eq!(ring.secrets(), [bytes]);
            let is_bytes = |content_type: &str| content_type == "application/octet-stream";
            assert!(ring.items().all(|item| is_bytes(&item.content_type)));
        });
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn two_puts_of_a_new_name_leave_one_item() {
    let (bus, keyring, first) = served(Ring::gnome());
    let second = keeper(&bus);
    // Both search before either stores.
    let (other_to, other) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for round in 0..20 {
                let _ = other_to.send(put(&second, &format!("name-{round}"), b"second"));
            }
        });
        for round in 0..20 {
            assert_eq!(put(&first, &format!("name-{round}"), b"first"), Ok(()));
        }
    });
    assert!(other.try_iter().all(|answer| answer == Ok(())));
    assert_eq!(keyring.with(|ring| ring.items().count()), 20);
    // Forced: the other program's item comes behind the search that found none.
    keyring.with(|ring| {
        ring.behind("SearchItems", |ring| {
            ring.plant(0, APP, "forced", b"theirs");
        });
    });
    assert_eq!(put(&first, "forced", b"ours"), Ok(()));
    assert_eq!(get(&first, "forced"), found(b"ours"));
    let deletes = keyring.with(|ring| ring.count("Delete"));
    assert_eq!(deletes, 0, "the service wrote over theirs");
    assert_eq!(keyring.with(|ring| ring.items().count()), 21);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn two_writers_without_replace_leave_one_item() {
    for theirs_is_later in [false, true] {
        let mut ring = Ring::gnome();
        ring.replaces = false;
        ring.behind("SearchItems", move |ring| {
            ring.clock = if theirs_is_later { 101 } else { 99 };
            ring.plant(0, APP, "token", b"theirs");
            ring.clock = 100;
        });
        let (_bus, keyring, keeper) = served(ring);
        assert_eq!(put(&keeper, "token", b"ours"), Ok(()));
        let left = keyring.with(|ring| ring.secrets());
        if theirs_is_later {
            // Theirs is the newer one, so ours goes with their own clean-up and not with ours.
            assert_eq!(left, [&b"theirs"[..], b"ours"]);
            assert_eq!(get(&keeper, "token"), found(b"theirs"));
        } else {
            assert_eq!(left, [b"ours"]);
        }
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_put_never_leaves_none() {
    let mut ring = Ring::gnome();
    ring.replaces = false;
    ring.behind("SearchItems", |ring| {
        ring.clock = 99;
        ring.plant(0, APP, "token", b"theirs");
        ring.clock = 100;
    });
    // The other program saw its own as the newer one, and deletes ours beside our clean-up.
    ring.behind("Delete", |ring| {
        let left: Vec<_> = ring.items().map(|item| item.path.clone()).collect();
        for path in left {
            ring.remove(&path);
        }
    });
    let (_bus, _keyring, keeper) = served(ring);
    assert_eq!(put(&keeper, "token", b"ours"), Ok(()));
    assert_eq!(get(&keeper, "token"), found(b"ours"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_put_removes_the_doubles() {
    let mut ring = Ring::gnome();
    ring.add_collection("second", false);
    ring.plant(1, APP, "token", b"1");
    ring.clock = 200;
    ring.plant(0, APP, "token", b"2");
    ring.clock = 150;
    ring.plant(0, APP, "token", b"3");
    ring.plant(0, APP, "another", b"4");
    // The clock was set back: what the put writes looks older than two of them.
    ring.clock = 50;
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    let left = keyring.with(|ring| ring.secrets());
    assert_eq!(left, [&b"new"[..], b"4"]);
    assert_eq!(get(&keeper, "token"), found(b"new"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_kill_between_store_and_cleanup_keeps_the_new_value() {
    let mut ring = Ring::gnome();
    ring.plant(0, APP, "token", b"1");
    ring.plant(0, APP, "token", b"2");
    ring.clock += 1;
    // The put ends at its first delete, as it would with its process.
    ring.wrong
        .insert("Delete", Wrong::Error("org.example.Killed"));
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(put(&keeper, "token", b"new"), Err(ErrorCode::Unavailable));
    assert_eq!(keyring.with(|ring| ring.items().count()), 2);
    assert_eq!(get(&keeper, "token"), found(b"new"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_item_given_twice_is_not_its_own_double() {
    let mut ring = Ring::gnome();
    ring.plant(0, APP, "token", b"old");
    ring.wrong.insert("SearchItems", Wrong::Twice);
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    assert_eq!(keyring.with(|ring| ring.secrets()), [b"new"]);
    assert_eq!(keyring.with(|ring| ring.count("Delete")), 0);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_item_gone_before_the_write_is_made() {
    let mut ring = Ring::gnome();
    let old = ring.plant(0, APP, "token", b"old");
    ring.behind("SearchItems", move |ring| ring.remove(&old));
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    assert_eq!(keyring.with(|ring| ring.secrets()), [b"new"]);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn delete_removes_every_match() {
    for mut ring in [Ring::gnome(), Ring::keepassxc()] {
        ring.add_collection("second", false);
        ring.plant(0, APP, "token", b"1");
        ring.plant(1, APP, "token", b"2");
        ring.plant(1, APP, "another", b"3");
        let gone = ring.plant(1, APP, "token", b"4");
        // One goes by itself behind the search.
        ring.behind("SearchItems", move |ring| ring.remove(&gone));
        let (_bus, keyring, keeper) = served(ring);
        assert_eq!(keeper.delete("token"), Ok(true));
        assert_eq!(keyring.with(|ring| ring.secrets()), [b"3"]);
        assert_eq!(keeper.delete("token"), Ok(false));
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_put_that_finds_nothing_stores_again() {
    let mut ring = Ring::gnome();
    let first = ring.plant(0, APP, "token", b"1");
    let second = ring.plant(0, APP, "token", b"2");
    // The clock is set back. A program beside this one saw the other item as the newer one: it
    // deletes what this put wrote, as this put deletes the other.
    ring.clock = 50;
    ring.behind("Delete", move |ring| {
        ring.remove(&first);
        ring.remove(&second);
    });
    let (_bus, _keyring, keeper) = served(ring);
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    assert_eq!(get(&keeper, "token"), found(b"new"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_write_as_the_wallet_closes_is_no_success() {
    // Alone, and beside another wallet that stays open: that one answers the next search.
    for (method, has_second) in [
        ("SetSecret", false),
        ("SetSecret", true),
        ("CreateItem", false),
        ("CreateItem", true),
    ] {
        let mut ring = Ring::kwallet();
        if has_second {
            ring.add_collection("second", false);
        }
        if method == "SetSecret" {
            ring.plant(0, APP, "token", b"old");
        }
        ring.ahead_of(method, |ring| ring.collections[0].is_locked = true);
        let (_bus, keyring, keeper) = served(ring);
        let answer = put(&keeper, "token", b"new");
        assert_eq!(
            answer,
            Err(ErrorCode::Unavailable),
            "{method}, {has_second}"
        );
        assert!(keyring.with(|ring| !ring.secrets().contains(&b"new".to_vec())));
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_clean_up_as_the_wallet_closes_is_no_success() {
    let mut ring = Ring::kwallet();
    ring.add_collection("second", false);
    ring.replaces = false;
    ring.behind("SearchItems", |ring| {
        ring.clock = 99;
        ring.plant(0, APP, "token", b"theirs");
        ring.clock = 100;
    });
    ring.ahead_of("Delete", |ring| ring.collections[0].is_locked = true);
    let (_bus, keyring, keeper) = served(ring);
    let answer = put(&keeper, "token", b"ours");
    assert_eq!(answer, Err(ErrorCode::Unavailable));
    assert_eq!(
        keyring.with(|ring| ring.items().count()),
        2,
        "both are left"
    );
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_item_named_apart_from_its_collection_is_checked() {
    let mut ring = Ring::kwallet();
    ring.add_collection("second", false);
    let path = ring.plant(0, APP, "token", b"old");
    ring.change(&path, |item| item.path = "/elsewhere/1".to_owned());
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(put(&keeper, "token", b"one"), Ok(()));
    keyring.with(|ring| {
        ring.ahead_of("SetSecret", |ring| ring.collections[0].is_locked = true);
    });
    let answer = put(&keeper, "token", b"two");
    assert_eq!(answer, Err(ErrorCode::Unavailable));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_delete_as_the_wallet_closes_is_no_success() {
    let mut ring = Ring::kwallet();
    ring.plant(0, APP, "token", b"kept");
    ring.ahead_of("Delete", |ring| ring.lock_all(true));
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(keeper.delete("token"), Err(ErrorCode::Locked));
    keyring.with(|ring| {
        ring.lock_all(false);
        ring.ahead_of("Delete", |ring| ring.lock_all(true));
    });
    assert_eq!(keeper.clear(), Err(ErrorCode::Locked));
    keyring.with(|ring| {
        ring.lock_all(false);
        ring.plant(0, APP, "token", b"older");
        // The clean-up of a put is a delete too.
        ring.ahead_of("Delete", |ring| ring.lock_all(true));
    });
    assert_eq!(put(&keeper, "token", b"new"), Err(ErrorCode::Unavailable));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_reference_of_keepassxc_is_refused() {
    let (_bus, keyring, keeper) = served(Ring::keepassxc());
    let reference = b"a{REF:P@I:46C9}b";
    assert_eq!(put(&keeper, "token", b"old"), Ok(()));
    let refused = Err(ErrorCode::Refused);
    assert_eq!(put(&keeper, "token", reference), refused, "over a secret");
    assert_eq!(get(&keeper, "token"), found(b"old"), "it stays");
    assert_eq!(put(&keeper, "new", reference), refused, "a new name");
    assert_eq!(get(&keeper, "new"), Ok(None));
    assert_eq!(keeper.delete("new"), Ok(true));
    assert_eq!(keyring.with(|ring| ring.secrets()), [b"old"]);
}
