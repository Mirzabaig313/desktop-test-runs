//! Each dictionary read back, each answer of the keychain, and what each call makes of them.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::{ErrorCode, Kept};
use framebind_test::free_spy::watch;

use super::{Items, Query, Service, Status};
use crate::tests::fake::{BUNDLE_ID, Device, Fault, Item, PARAM, SERVICE, TODAYS_CLASS};

const NAME: &str = "token";
const ANOTHER_APPS: &str = "dev.framebind.test.other.framebind.secure_store";

fn secret(bytes: &[u8]) -> Secret {
    Secret::new(bytes.to_vec().into())
}

fn service() -> Service {
    Service::of_app(BUNDLE_ID).expect("the id has characters")
}

/// Runs `work` on the app's items on `device`.
fn on<T>(device: &Device, work: impl FnOnce(Items<'_>) -> T) -> T {
    work(Items::new(device, &service(), &AtomicBool::new(false)))
}

/// Makes each call that an app can lead to, a put of an old name and of a new one among them.
fn every_call(device: &Device) {
    on(device, |items| {
        items.put(NAME, &secret(b"a")).expect("a new item");
        items.put(NAME, &secret(b"bc")).expect("an old item");
        items.look(NAME).expect("a look");
        items.count().expect("a count");
        items.get(NAME).expect("a get");
        items.check_access().expect("the keychain answers");
        items.delete(NAME).expect("a delete");
        items.clear().expect("a clear");
    });
}

fn words(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    let pairs = pairs.iter();
    pairs.map(|&(k, v)| (k.to_owned(), v.to_owned())).collect()
}

#[test]
fn each_dictionary_is_as_designed() {
    let device = Device::new();
    every_call(&device);
    let base = [
        ("Class", "generic password"),
        ("Service", SERVICE),
        ("UseDataProtectionKeychain", "true"),
        ("Synchronizable", "false"),
    ];
    let with = |more: &[(&str, &str)]| words(&[&base[..], more].concat());
    let one = with(&[("Account", NAME)]);
    let changes = |len| words(&[("Accessible", TODAYS_CLASS), ("ValueData", len)]);
    let expected = [
        ("update", one.clone()),
        ("changes", changes("1 bytes")),
        (
            "add",
            with(&[
                ("Account", NAME),
                ("Accessible", TODAYS_CLASS),
                ("ValueData", "1 bytes"),
            ]),
        ),
        ("update", one.clone()),
        ("changes", changes("2 bytes")),
        ("find", one.clone()),
        (
            "count",
            with(&[("MatchLimit", "all"), ("ReturnPersistentRef", "true")]),
        ),
        (
            "read",
            with(&[
                ("Account", NAME),
                ("MatchLimit", "one"),
                ("ReturnData", "true"),
            ]),
        ),
        ("update", with(&[("Account", "no name")])),
        ("changes", words(&[("Accessible", TODAYS_CLASS)])),
        ("delete", one),
        ("delete", with(&[])),
    ];
    assert_eq!(device.state().asked, expected);
}

/// What `key` is in every dictionary that is no `changes`.
fn in_every_query(key: &str) -> Vec<Option<String>> {
    let device = Device::new();
    every_call(&device);
    let state = device.state();
    let queries = state.asked.iter().filter(|(step, _)| *step != "changes");
    queries.map(|(_, words)| words.get(key).cloned()).collect()
}

#[test]
fn nothing_ever_names_the_login_keychain() {
    let switches = in_every_query("UseDataProtectionKeychain");
    assert_eq!(switches, vec![Some("true".to_owned()); 9]);
}

#[test]
fn every_query_turns_icloud_off() {
    let switches = in_every_query("Synchronizable");
    assert_eq!(switches, vec![Some("false".to_owned()); 9]);
}

#[test]
fn every_query_names_the_apps_service() {
    let services = in_every_query("Service");
    assert_eq!(services, vec![Some(SERVICE.to_owned()); 9]);
}

#[test]
fn every_item_is_for_this_device_only() {
    let device = Device::new();
    on(&device, |items| items.put(NAME, &secret(b"a"))).expect("a put");
    assert_eq!(device.state().items, [Item::of(SERVICE, NAME, b"a")]);
}

#[test]
fn an_update_writes_the_accessible_class_too() {
    let old = Item {
        class: "always".to_owned(),
        ..Item::of(SERVICE, NAME, b"old")
    };
    let device = Device::new().holding(&[old]);
    on(&device, |items| items.put(NAME, &secret(b"new"))).expect("a put");
    assert_eq!(device.state().items, [Item::of(SERVICE, NAME, b"new")]);
}

#[test]
fn a_put_updates_before_it_adds() {
    let device = Device::new();
    on(&device, |items| items.put(NAME, &secret(b"a"))).expect("a new item");
    assert_eq!(device.steps(), ["update", "add"]);
    on(&device, |items| items.put(NAME, &secret(b"b"))).expect("an old item");
    assert_eq!(device.steps(), ["update"]);
}

#[test]
fn an_item_added_meanwhile_is_updated() {
    let device = Device::new();
    device.state().added_meanwhile = Some(Item::of(SERVICE, NAME, b"theirs"));
    on(&device, |items| items.put(NAME, &secret(b"ours"))).expect("a put");
    assert_eq!(device.steps(), ["update", "add", "update"]);
    assert_eq!(device.kept()[NAME], b"ours");
}

#[test]
fn a_put_that_finds_no_way_is_an_error() {
    let device = Device::new();
    device.fails("add", Fault::Keychain(Status::DUPLICATE_ITEM));
    let put = on(&device, |items| items.put(NAME, &secret(b"a")));
    assert_eq!(put, Err(ErrorCode::Unavailable));
    assert_eq!(device.steps(), ["update", "add", "update"]);
}

#[test]
fn another_apps_item_is_not_found() {
    let device = Device::new().holding(&[Item::of(ANOTHER_APPS, NAME, b"theirs")]);
    on(&device, |items| {
        assert_eq!(items.look(NAME), Ok(Kept::Nothing));
        assert_eq!(items.count(), Ok(0));
        assert!(items.get(NAME).expect("a get").is_none());
        assert_eq!(items.delete(NAME), Ok(false));
        assert_eq!(items.clear(), Ok(()));
        items.put(NAME, &secret(b"ours")).expect("a put");
        assert_eq!(items.count(), Ok(1));
        assert_eq!(items.clear(), Ok(()));
    });
    assert_eq!(
        device.state().items,
        [Item::of(ANOTHER_APPS, NAME, b"theirs")]
    );
}

#[test]
fn an_app_with_no_id_has_no_service() {
    assert!(Service::of_app("").is_none());
}

#[test]
fn clear_deletes_every_item() {
    let kept = ["a", "b", "c"].map(|name| Item::of(SERVICE, name, b"x"));
    let device = Device::new().holding(&kept);
    assert_eq!(on(&device, |items| items.count()), Ok(3));
    assert_eq!(on(&device, |items| items.clear()), Ok(()));
    assert!(device.state().items.is_empty());
}

#[test]
fn a_delete_says_whether_it_was_there() {
    let device = Device::new().holding(&[Item::of(SERVICE, NAME, b"x")]);
    assert_eq!(on(&device, |items| items.delete(NAME)), Ok(true));
    assert_eq!(on(&device, |items| items.delete(NAME)), Ok(false));
}

/// The keychain deletes it by itself; no error reaches the app.
#[test]
fn a_damaged_item_reads_none() {
    let damaged = Item {
        is_damaged: true,
        ..Item::of(SERVICE, NAME, b"x")
    };
    let device = Device::new().holding(&[damaged]);
    let got = on(&device, |items| items.get(NAME)).expect("no error");
    assert!(got.is_none());
    on(&device, |items| items.put(NAME, &secret(b"new"))).expect("a put");
    assert_eq!(device.kept()[NAME], b"new");
}

/// What each call answers when the keychain answers it `status`.
fn answers(status: Status) -> Vec<Option<ErrorCode>> {
    let device = Device::new().holding(&[Item::of(SERVICE, NAME, b"x")]);
    for step in ["find", "read", "count", "update", "delete"] {
        device.fails(step, Fault::Keychain(status));
    }
    let answers = on(&device, |items| {
        vec![
            items.look(NAME).err(),
            items.get(NAME).err(),
            items.count().err(),
            items.put(NAME, &secret(b"y")).err(),
            items.delete(NAME).err(),
            items.clear().err(),
            items.check_access().err(),
        ]
    });
    assert_eq!(device.kept()[NAME], b"x", "an error changes nothing");
    answers
}

#[test]
fn each_status_has_its_answer() {
    let table = [
        (-34018, ErrorCode::NotSigned),
        (-25308, ErrorCode::Locked),
        (-34, ErrorCode::Io),
        (-36, ErrorCode::Io),
        // No name here: `errSecParam`, `errSecNotAvailable`, `errSecInteractionRequired`,
        // `errSecDecode`, `errSecRestrictedAPI`, `errSecUserCanceled`, and numbers nobody gave out.
        (-50, ErrorCode::Unavailable),
        (-25291, ErrorCode::Unavailable),
        (-25315, ErrorCode::Unavailable),
        (-26275, ErrorCode::Unavailable),
        (-34020, ErrorCode::Unavailable),
        (-128, ErrorCode::Unavailable),
        (-2070, ErrorCode::Unavailable),
        (1, ErrorCode::Unavailable),
        (i32::MIN, ErrorCode::Unavailable),
    ];
    for (status, code) in table {
        assert_eq!(answers(Status(status)), [Some(code); 7], "{status}");
    }
}

#[test]
fn a_failed_add_is_the_puts_answer() {
    for (status, code) in [
        (Status::MISSING_ENTITLEMENT, ErrorCode::NotSigned),
        (Status::INTERACTION_NOT_ALLOWED, ErrorCode::Locked),
        (Status::DISK_FULL, ErrorCode::Io),
        (Status::ITEM_NOT_FOUND, ErrorCode::Unavailable),
        (PARAM, ErrorCode::Unavailable),
    ] {
        let device = Device::new();
        device.fails("add", Fault::Keychain(status));
        let put = on(&device, |items| items.put(NAME, &secret(b"a")));
        assert_eq!(put, Err(code), "{status:?}");
    }
}

#[test]
fn no_entitlement_is_not_signed() {
    // On an iPhone a search says it too, on a Mac a write alone.
    for is_a_mac in [false, true] {
        let device = Device::new();
        device.state().is_unsigned = true;
        device.state().is_a_mac = is_a_mac;
        on(&device, |items| {
            assert_eq!(items.look(NAME), Err(ErrorCode::NotSigned));
            assert_eq!(items.get(NAME).err(), Some(ErrorCode::NotSigned));
            assert_eq!(items.count(), Err(ErrorCode::NotSigned));
            assert_eq!(items.put(NAME, &secret(b"a")), Err(ErrorCode::NotSigned));
            assert_eq!(items.clear(), Err(ErrorCode::NotSigned));
            assert_eq!(items.check_access(), Err(ErrorCode::NotSigned));
        });
    }
}

/// "None" is a lost secret to an app, so a search that found nothing is not enough for it.
#[test]
fn none_is_said_only_with_access() {
    for (status, code) in [
        (Status::MISSING_ENTITLEMENT, ErrorCode::NotSigned),
        (PARAM, ErrorCode::Unavailable),
    ] {
        let device = Device::new();
        device.fails("update", Fault::Keychain(status));
        on(&device, |items| {
            assert_eq!(items.look(NAME), Err(code));
            assert_eq!(items.get(NAME).err(), Some(code));
            assert_eq!(items.count(), Err(code));
        });
    }
}

#[test]
fn the_access_is_asked_for_once() {
    let device = Device::new();
    let (service, has_access) = (service(), AtomicBool::new(false));
    for expected in [&["read", "update"][..], &["read"], &["read"]] {
        let items = Items::new(&device, &service, &has_access);
        assert!(items.get(NAME).expect("a get").is_none());
        assert_eq!(device.steps(), expected);
    }
}

/// A refusal is not remembered: the reason can be one that passes.
#[test]
fn a_refused_access_is_asked_for_again() {
    let device = Device::new();
    let (service, has_access) = (service(), AtomicBool::new(false));
    let items = Items::new(&device, &service, &has_access);
    device.fails("update", Fault::Keychain(PARAM));
    assert_eq!(items.count(), Err(ErrorCode::Unavailable));
    assert_eq!(items.count(), Err(ErrorCode::Unavailable));
    device.works_again();
    assert_eq!(items.count(), Ok(0));
}

/// The first-run rule's note is no item of the app's.
#[test]
fn the_note_is_no_item() {
    let device = Device::new();
    on(&device, |items| {
        assert_eq!(items.find_note(), Status::ITEM_NOT_FOUND);
        assert_eq!(items.leave_note(), Ok(()));
        assert_eq!(items.leave_note(), Ok(()), "one that is there is as good");
        assert_eq!(items.count(), Ok(0));
        assert_eq!(items.clear(), Ok(()));
        assert_eq!(items.delete_every_item(), Status::ITEM_NOT_FOUND);
        assert_eq!(items.find_note(), Status::SUCCESS);
    });
    let note = "dev.framebind.test.app.framebind.secure_store.keep";
    assert_eq!(device.state().items, [Item::of(note, "keep", b"keep")]);
}

/// The question about the access is an update of nothing: it adds, changes and opens no item.
#[test]
fn a_check_of_the_access_changes_nothing() {
    let old = Item {
        class: "always".to_owned(),
        ..Item::of(SERVICE, NAME, b"x")
    };
    let device = Device::new().holding(std::slice::from_ref(&old));
    assert_eq!(on(&device, |items| items.check_access()), Ok(()));
    assert_eq!(device.state().items, [old]);
    assert_eq!(device.steps(), ["update"]);
}

#[test]
fn a_locked_phone_is_locked() {
    let device = Device::new().holding(&[Item::of(SERVICE, NAME, b"x")]);
    device.state().is_locked = true;
    on(&device, |items| {
        assert_eq!(items.get(NAME).err(), Some(ErrorCode::Locked));
        assert_eq!(items.look(NAME), Err(ErrorCode::Locked));
        assert_eq!(items.count(), Err(ErrorCode::Locked));
        assert_eq!(items.put(NAME, &secret(b"y")), Err(ErrorCode::Locked));
        assert_eq!(items.put("new", &secret(b"y")), Err(ErrorCode::Locked));
    });
    assert_eq!(device.kept()[NAME], b"x");
}

#[test]
fn debug_shows_the_keys_alone() {
    let (service, secret) = (service(), secret(b"hidden bytes"));
    let shown = format!("{:?}", Query::new_item(&service, "hidden-name", &secret));
    assert_eq!(
        shown,
        "[Class, Service, UseDataProtectionKeychain, Synchronizable, Account, Accessible, ValueData]"
    );
}

/// The fake's own copies are its own: a refused put makes none.
#[test]
fn no_copy_of_a_secret_is_left() {
    let device = Device::new();
    device.fails("update", Fault::Keychain(Status::ITEM_NOT_FOUND));
    device.fails("add", Fault::Keychain(PARAM));
    let bytes = secret(b"a marked secret");
    let ((), freed) = watch("a marked secret", || {
        let put = on(&device, |items| items.put(NAME, &bytes));
        assert_eq!(put, Err(ErrorCode::Unavailable));
        drop(bytes);
    });
    assert_eq!(freed, 0, "a block was freed with the secret in it");
}
