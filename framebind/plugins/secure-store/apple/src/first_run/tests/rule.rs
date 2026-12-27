//! The rule over a fake phone, step by step.

use std::io::ErrorKind;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Barrier};
use std::thread;

use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::{ErrorCode, SecretKeeper, Strength};

use crate::first_run::FirstRun;
use crate::items::{Items, Status};
use crate::keeper::KeychainKeeper;
use crate::tests::fake::{Device, Fault, Files, Item, Process, SERVICE, app_bundle};

const ANY: Strength = Strength::any_strength();
const OLD: &str = "an-old-installs";
const RULE: [&str; 9] = [
    "open marker",
    "find",
    "make folder",
    "make pending",
    "delete",
    "rename",
    "sync marker",
    "sync folder",
    "sync parent",
];
const SYNCS: [&str; 3] = ["sync marker", "sync folder", "sync parent"];
const ANOTHER_APPS: &str = "dev.framebind.test.other.framebind.secure_store";

fn secret() -> Secret {
    Secret::new(b"new".to_vec().into())
}

/// A phone whose app was deleted: its items are there, and its folder is not.
fn after_an_uninstall() -> Device {
    Device::new().holding(&[
        Item::of(SERVICE, OLD, b"x"),
        Item::of(SERVICE, "another", b"y"),
    ])
}

/// The first call of a new process.
fn first_call(device: &Device) -> Result<usize, ErrorCode> {
    Process::on_an_iphone(device).keeper().count()
}

fn put(keeper: &KeychainKeeper, name: &str) -> Result<(), ErrorCode> {
    keeper.put(name, &secret(), ANY)
}

#[test]
fn a_new_install_erases_old_items() {
    let device = after_an_uninstall();
    assert_eq!(first_call(&device), Ok(0));
    assert_eq!(device.steps()[..9], RULE);
    assert!(device.kept().is_empty());
    let files = Files {
        folder: true,
        pending: false,
        marker: true,
    };
    assert_eq!(device.state().files, files);
}

#[test]
fn another_apps_items_are_not_erased() {
    let theirs = Item::of(ANOTHER_APPS, OLD, b"z");
    let device = after_an_uninstall().holding(std::slice::from_ref(&theirs));
    assert_eq!(first_call(&device), Ok(0));
    assert_eq!(device.state().items, [theirs]);
}

/// A restart of the app or of the phone, and an update of the app or of the system: the folder is
/// as it was.
#[test]
fn a_marker_keeps_the_items() {
    let device = after_an_uninstall();
    device.state().files.marker = true;
    for _ in 0..3 {
        assert_eq!(first_call(&device), Ok(2));
        assert_eq!(device.steps(), ["open marker", "count"]);
    }
}

#[test]
fn an_update_of_the_app_erases_nothing() {
    let device = Device::new();
    put(&Process::on_an_iphone(&device).keeper(), "kept").expect("a put");
    assert_eq!(first_call(&device), Ok(1));
    assert_eq!(device.kept()["kept"], b"new");
}

/// The files of a backup come with the marker, the items stay on the old phone.
#[test]
fn a_restored_phone_starts_with_none() {
    let device = Device::with_marker();
    assert_eq!(first_call(&device), Ok(0));
    assert_eq!(device.steps(), ["open marker", "count", "update"]);
    assert!(device.state().files.marker);
}

/// A marker beside a pending file is not known to occur. The marker decides.
#[test]
fn a_marker_beside_a_pending_file_keeps_the_items() {
    let device = after_an_uninstall();
    device.state().files = Files {
        folder: true,
        pending: true,
        marker: true,
    };
    assert_eq!(first_call(&device), Ok(2));
}

#[test]
fn an_existing_pending_file_goes_on() {
    let device = after_an_uninstall();
    device.state().files = Files {
        folder: true,
        pending: true,
        marker: false,
    };
    assert_eq!(first_call(&device), Ok(0));
    assert_eq!(device.steps()[..9], RULE);
    assert!(device.state().files.marker);
}

/// Fails `step` with `kind`, and looks that nothing was erased and no later step was made.
fn erases_nothing_when(step: &'static str, kind: ErrorKind) {
    let device = after_an_uninstall();
    device.fails(step, Fault::File(kind));
    let before = device.kept();
    let keeper = Process::on_an_iphone(&device).keeper();
    for _ in 0..2 {
        assert_eq!(put(&keeper, "new"), Err(ErrorCode::Io), "{step}: {kind:?}");
        assert_eq!(device.steps().last(), Some(&step));
    }
    assert_eq!(device.kept(), before, "{step}: {kind:?}");
    assert!(!device.state().files.marker);
}

const FAILURES: [ErrorKind; 6] = [
    ErrorKind::PermissionDenied,
    ErrorKind::NotADirectory,
    ErrorKind::StorageFull,
    ErrorKind::ReadOnlyFilesystem,
    ErrorKind::Unsupported,
    ErrorKind::Other,
];

#[test]
fn a_folder_that_cannot_be_read_erases_nothing() {
    for kind in FAILURES {
        erases_nothing_when("open marker", kind);
    }
}

#[test]
fn a_folder_that_cannot_be_made_erases_nothing() {
    for kind in FAILURES {
        erases_nothing_when("make folder", kind);
    }
    // Its parent is missing: the path is not the app's.
    erases_nothing_when("make folder", ErrorKind::NotFound);
}

#[test]
fn a_pending_file_that_cannot_be_made_erases_nothing() {
    for kind in FAILURES {
        erases_nothing_when("make pending", kind);
    }
    erases_nothing_when("make pending", ErrorKind::NotFound);
}

#[test]
fn a_failed_delete_writes_no_marker() {
    for (status, code) in [
        (Status::INTERACTION_NOT_ALLOWED, ErrorCode::Locked),
        (Status::MISSING_ENTITLEMENT, ErrorCode::NotSigned),
        (Status::IO, ErrorCode::Io),
        (Status(-1), ErrorCode::Unavailable),
    ] {
        let device = after_an_uninstall();
        device.fails("delete", Fault::Keychain(status));
        let keeper = Process::on_an_iphone(&device).keeper();
        assert_eq!(put(&keeper, "new"), Err(code), "{status:?}");
        assert_eq!(device.steps(), RULE[..5]);
        assert!(!device.state().files.marker);
        // The next call begins again, and finishes.
        device.works_again();
        assert_eq!(put(&keeper, "new"), Ok(()));
        assert_eq!(device.kept().into_keys().collect::<Vec<_>>(), ["new"]);
    }
}

#[test]
fn nothing_to_delete_is_success() {
    let device = Device::new();
    assert_eq!(first_call(&device), Ok(0));
    assert!(device.state().files.marker);
}

#[test]
fn a_failed_rename_is_no_first_run() {
    let device = after_an_uninstall();
    device.fails("rename", Fault::File(ErrorKind::StorageFull));
    let keeper = Process::on_an_iphone(&device).keeper();
    assert_eq!(put(&keeper, "new"), Err(ErrorCode::Io));
    assert!(device.kept().is_empty(), "no put without a marker");
    device.works_again();
    assert_eq!(put(&keeper, "new"), Ok(()));
    assert_eq!(first_call(&device), Ok(1));
}

#[test]
fn a_missing_folder_is_made() {
    let device = Device::new();
    assert_eq!(first_call(&device), Ok(0));
    assert!(device.state().files.folder);
}

#[test]
fn the_marker_and_its_folder_are_synced_before_a_put() {
    let device = after_an_uninstall();
    put(&Process::on_an_iphone(&device).keeper(), "new").expect("a put");
    let steps = device.steps();
    assert_eq!(steps[..9], RULE);
    assert_eq!(steps[9..], ["open marker", "update", "add"]);
}

#[test]
fn a_marker_found_is_synced_before_the_first_put() {
    let device = Device::with_marker();
    let keeper = Process::on_an_iphone(&device).keeper();
    assert_eq!(keeper.count(), Ok(0));
    assert_eq!(
        device.steps(),
        ["open marker", "count", "update"],
        "a read needs no sync"
    );
    put(&keeper, "a").expect("the first put");
    assert_eq!(
        device.steps(),
        [
            "open marker",
            "sync marker",
            "sync folder",
            "sync parent",
            "update",
            "add"
        ]
    );
    put(&keeper, "b").expect("the second put");
    assert_eq!(
        device.steps(),
        ["open marker", "update", "add"],
        "one sync in each run"
    );
}

/// A secret that came before the marker is on the disk could be erased at the next start.
#[test]
fn no_put_comes_before_a_sync() {
    for step in SYNCS {
        for device in [Device::new(), Device::with_marker()] {
            device.fails(step, Fault::File(ErrorKind::Other));
            let keeper = Process::on_an_iphone(&device).keeper();
            for _ in 0..2 {
                assert_eq!(put(&keeper, "new"), Err(ErrorCode::Io), "{step}");
            }
            assert!(device.kept().is_empty(), "{step}");
            device.works_again();
            assert_eq!(put(&keeper, "new"), Ok(()));
            device.cut_the_power();
            assert_eq!(first_call(&device), Ok(1), "{step}: the put was erased");
        }
    }
}

/// The app emptied its folder while it ran, before its first put and after it.
#[test]
fn a_marker_that_went_is_made_again() {
    let device = Device::new();
    let keeper = Process::on_an_iphone(&device).keeper();
    assert_eq!(keeper.count(), Ok(0));
    for (count, name) in [(1, "first"), (2, "second")] {
        device.state().files = Files::default();
        device.steps();
        assert_eq!(put(&keeper, name), Ok(()));
        let made = [
            "open marker",
            "make folder",
            "make pending",
            "rename",
            "sync marker",
            "sync folder",
            "sync parent",
            "update",
            "add",
        ];
        assert_eq!(device.steps(), made, "nothing is erased");
        device.cut_the_power();
        assert_eq!(first_call(&device), Ok(count), "the next start erased it");
    }
}

#[test]
fn a_marker_that_cannot_be_made_stops_a_put() {
    for step in ["open marker", "make folder", "make pending", "rename"] {
        for kind in [ErrorKind::PermissionDenied, ErrorKind::StorageFull] {
            let device = Device::with_marker();
            let keeper = Process::on_an_iphone(&device).keeper();
            put(&keeper, "old").expect("a put, after which the marker is synced");
            device.state().files = Files::default();
            device.fails(step, Fault::File(kind));
            for _ in 0..2 {
                assert_eq!(put(&keeper, "new"), Err(ErrorCode::Io), "{step}");
                assert_eq!(device.steps().last(), Some(&step), "it went on");
            }
            assert_eq!(device.kept().len(), 1, "{step}");
        }
    }
}

/// Only a finished rule says that what is there is this install's.
#[test]
fn an_unfinished_rule_prepares_no_put() {
    let device = after_an_uninstall();
    let progress = Box::leak(Box::default());
    let rule = FirstRun::unless_on_a_mac(false, Arc::new(device.clone()), progress);
    let service = app_bundle().service().expect("an app with an id");
    let has_access = AtomicBool::new(false);
    let items = Items::new(&device, &service, &has_access);
    let prepared = rule.expect("an iPhone").prepare_a_put(&items);
    assert_eq!(prepared, Err(ErrorCode::Unavailable));
    assert!(device.steps().is_empty());
}

/// The note in the keychain stands for the marker that such a disk can lose.
#[test]
fn a_disk_that_cannot_sync_loses_nothing() {
    for step in SYNCS {
        for device in [Device::new(), Device::with_marker()] {
            device.fails(step, Fault::File(ErrorKind::Unsupported));
            let keeper = Process::on_an_iphone(&device).keeper();
            assert_eq!(put(&keeper, "first"), Ok(()), "{step}: refused for ever");
            device.state().files = Files::default();
            let next = Process::on_an_iphone(&device).keeper();
            assert_eq!(next.count(), Ok(1), "{step}: the next start erased it");
            assert_eq!(put(&next, "second"), Ok(()), "{step}");
            device.state().files = Files::default();
            assert_eq!(first_call(&device), Ok(2), "{step}");
        }
    }
}

#[test]
fn no_put_comes_before_the_note() {
    let device = Device::with_marker();
    device.fails("sync folder", Fault::File(ErrorKind::Unsupported));
    device.fails("add", Fault::Keychain(Status::INTERACTION_NOT_ALLOWED));
    let keeper = Process::on_an_iphone(&device).keeper();
    assert_eq!(put(&keeper, "new"), Err(ErrorCode::Locked));
    let steps = device.steps();
    assert_eq!(steps.last(), Some(&"add"));
    assert!(!steps.contains(&"update"), "the put itself began");
}

/// Whether the note is there is as certain as whether the marker is.
#[test]
fn a_note_that_cannot_be_sought_erases_nothing() {
    for (status, code) in [
        (Status::INTERACTION_NOT_ALLOWED, ErrorCode::Locked),
        (Status::MISSING_ENTITLEMENT, ErrorCode::NotSigned),
        (Status(-1), ErrorCode::Unavailable),
    ] {
        let device = after_an_uninstall();
        device.fails("find", Fault::Keychain(status));
        assert_eq!(first_call(&device), Err(code));
        assert_eq!(device.kept().len(), 2);
        assert_eq!(device.steps(), ["open marker", "find"]);
    }
}

/// A disk that can sync leaves no note, so the next install does start empty.
#[test]
fn a_disk_that_can_sync_leaves_no_note() {
    let device = Device::new();
    put(&Process::on_an_iphone(&device).keeper(), "mine").expect("a put");
    assert_eq!(device.state().items.len(), 1);
}

#[test]
fn two_first_calls_erase_once() {
    let device = after_an_uninstall();
    let keeper = Process::on_an_iphone(&device).keeper();
    assert_eq!(keeper.count(), Ok(0));
    assert_eq!(keeper.count(), Ok(0));
    let steps = device.steps();
    assert_eq!(steps.iter().filter(|step| **step == "delete").count(), 1);
}

/// The scene ended and came back in one process, and both halves call at once.
#[test]
fn two_halves_run_the_first_run_rule_once() {
    for _ in 0..50 {
        let device = after_an_uninstall();
        let process = Process::on_an_iphone(&device);
        let together = Arc::new(Barrier::new(2));
        let calls = ["first", "second"].map(|name| {
            let (keeper, together) = (process.keeper(), Arc::clone(&together));
            thread::spawn(move || {
                together.wait();
                put(&keeper, name)
            })
        });
        for call in calls {
            assert_eq!(call.join().expect("no panic"), Ok(()));
        }
        let steps = device.steps();
        for step in RULE {
            // Each of the two puts opens the marker once more.
            let expected = if step == "open marker" { 3 } else { 1 };
            let count = steps.iter().filter(|made| **made == step).count();
            assert_eq!(count, expected, "{step}");
        }
        assert_eq!(steps[..9], RULE, "a call came into the rule");
        assert_eq!(device.kept().len(), 2, "a put was erased");
    }
}

#[test]
fn a_second_uninstall_erases_again() {
    let device = Device::new();
    for _ in 0..2 {
        assert_eq!(first_call(&device), Ok(0));
        put(&Process::on_an_iphone(&device).keeper(), "mine").expect("a put");
        device.uninstall();
    }
}
