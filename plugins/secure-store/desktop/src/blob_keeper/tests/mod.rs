//! The keeper over a stand-in for Windows' encryption and real files, on every system.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use framebind_core::plugin::PluginError;
use framebind_plugin_secure_store::platform::testing::Bench;
use framebind_plugin_secure_store::platform::{SecureStoreEngine, UNLOCK};
use framebind_test::free_spy::watch;
use framebind_test::plugin::half::HalfDriver;

use super::*;
use crate::blob::codes;
use crate::tests::folder::{TemporaryFolder, names_in};

mod fake;
mod shared;

use fake::FakeWindows;

const APP: &str = "org.example.app";
const ANY: Strength = Strength::any_strength();
const HARDWARE: Strength = Strength::any_strength().in_hardware();

fn secret(bytes: &[u8]) -> Secret {
    Secret::new(bytes.to_vec().into())
}

/// The bytes that the keeper finds under `name`.
fn get(keeper: &BlobKeeper, name: &str) -> Result<Option<Vec<u8>>, ErrorCode> {
    let found = keeper.get(name, ANY)?;
    Ok(found.map(|found| found.secret().expose().to_vec()))
}

fn put(keeper: &BlobKeeper, name: &str, bytes: &[u8]) -> Result<(), ErrorCode> {
    keeper.put(name, &secret(bytes), ANY)
}

fn found(bytes: &[u8]) -> Result<Option<Vec<u8>>, ErrorCode> {
    Ok(Some(bytes.to_vec()))
}

/// The file of `name` in a store of [`APP`] in `base`.
fn file(base: &TemporaryFolder, name: &str) -> PathBuf {
    let folder = base.join(APP).join("secure-store");
    folder.join(format!("s-{name}.blob"))
}

#[test]
fn a_put_then_get_returns_the_secret() {
    let windows = FakeWindows::new();
    let keeper = windows.keeper(APP);
    assert_eq!(get(&keeper, "token"), Ok(None));
    for bytes in [b"one".as_slice(), b"two"] {
        assert_eq!(put(&keeper, "token", bytes), Ok(()));
        assert_eq!(
            get(&windows.keeper(APP), "token"),
            found(bytes),
            "a new run"
        );
    }
    let there = fs::read(file(&windows.base, "token")).expect("a file");
    assert!(!there.windows(3).any(|part| part == b"two"), "not plain");
    assert_eq!(keeper.look("token"), Ok(Kept::Secret));
    assert_eq!(keeper.look("other"), Ok(Kept::Nothing));
    assert_eq!(keeper.count(), Ok(1));
    assert_eq!(keeper.delete("token"), Ok(true));
    assert_eq!(keeper.delete("token"), Ok(false));
}

#[test]
fn a_file_renamed_to_another_name_is_corrupt() {
    let windows = FakeWindows::new();
    let keeper = windows.keeper(APP);
    put(&keeper, "token", b"one").expect("a put");
    fs::copy(file(&windows.base, "token"), file(&windows.base, "other")).expect("copied");
    assert_eq!(get(&keeper, "other"), Err(ErrorCode::Corrupt));
    assert_eq!(get(&keeper, "token"), found(b"one"));
}

#[test]
fn a_file_of_another_app_is_corrupt() {
    let windows = FakeWindows::new();
    let (ours, theirs) = (windows.keeper(APP), windows.keeper("org.example.other"));
    put(&ours, "token", b"one").expect("a put");
    put(&theirs, "token", b"two").expect("a put");
    let of_theirs = windows
        .base
        .join("org.example.other/secure-store/s-token.blob");
    fs::copy(of_theirs, file(&windows.base, "token")).expect("copied");
    assert_eq!(get(&ours, "token"), Err(ErrorCode::Corrupt));
}

#[test]
fn an_id_in_another_case_opens_it() {
    let windows = FakeWindows::new();
    put(&windows.keeper("Org.Example.App"), "token", b"one").expect("a put");
    let keeper = windows.keeper("org.example.APP");
    assert_eq!(get(&keeper, "token"), found(b"one"));
}

#[test]
fn every_program_of_the_user_can_read() {
    let windows = FakeWindows::new();
    let keeper = windows.keeper(APP);
    assert_eq!(keeper.readers(), Readers::AnyProgramOfTheUser);
    for strength in [ANY, HARDWARE] {
        let key = keeper.security(strength);
        assert_eq!(key, Ok(KeyHolder::SignInPassword));
    }
    fs::remove_dir(&**windows.base).expect("empty");
    assert_eq!(
        keeper.security(ANY),
        Err(ErrorCode::Unavailable),
        "no store"
    );
}

#[test]
fn in_hardware_is_no_hardware() {
    let windows = FakeWindows::new();
    let keeper = windows.keeper(APP);
    assert_eq!(keeper.has_hardware(), Ok(Hardware::CertainlyNone));
    let refused = Err(ErrorCode::NoHardware);
    assert_eq!(keeper.put("token", &secret(b"x"), HARDWARE), refused);
    assert_eq!(names_in(&windows.base).len(), 0, "nothing is written");

    put(&keeper, "token", b"one").expect("a put");
    windows.fail_opening(Some(codes::BAD_KEY_STATE));
    let weaker = keeper.get("token", HARDWARE).err();
    assert_eq!(weaker, Some(ErrorCode::TooWeak), "it is judged unopened");
    assert!(
        keeper
            .get("other", HARDWARE)
            .is_ok_and(|none| none.is_none())
    );
}

#[test]
fn a_put_leaves_a_newer_apps_file_alone() {
    let windows = FakeWindows::new();
    let keeper = windows.keeper(APP);
    put(&keeper, "token", b"one").expect("a put");
    let path = file(&windows.base, "token");
    for newer in [&[2][..], b"\x01\x02a file with the chip", &[0xff; 40_000]] {
        fs::write(&path, newer).expect("written");
        assert_eq!(keeper.look("token"), Ok(Kept::UnknownVersion));
        assert_eq!(get(&keeper, "token"), Err(ErrorCode::UnknownVersion));
        assert_eq!(keeper.count(), Ok(1), "it counts");
        let refused = put(&keeper, "token", b"two");
        assert_eq!(refused, Err(ErrorCode::UnknownVersion));
        assert_eq!(fs::read(&path).ok().as_deref(), Some(newer), "it stays");
        assert_eq!(names_in(path.parent().expect("a folder")), ["s-token.blob"]);
    }
}

#[test]
fn delete_and_clear_remove_a_newer_file() {
    let windows = FakeWindows::new();
    let keeper = windows.keeper(APP);
    put(&keeper, "token", b"one").expect("a put");
    let path = file(&windows.base, "token");
    fs::write(&path, [2]).expect("written");
    assert_eq!(keeper.delete("token"), Ok(true));
    fs::write(&path, [1, 2]).expect("written");
    assert_eq!(keeper.clear(), Ok(()));
    assert!(!path.exists());
}

#[test]
fn a_put_replaces_a_damaged_file() {
    let windows = FakeWindows::new();
    let keeper = windows.keeper(APP);
    put(&keeper, "token", b"one").expect("a put");
    for damaged in [
        &[][..],
        &[0; 100],
        &[1],
        b"\x01\x01\x04\0\0\0abc",
        &[1; 40_000],
    ] {
        fs::write(file(&windows.base, "token"), damaged).expect("written");
        assert_eq!(keeper.look("token"), Ok(Kept::Secret), "never nothing");
        assert_eq!(get(&keeper, "token"), Err(ErrorCode::Corrupt));
        assert_eq!(put(&keeper, "token", b"two"), Ok(()));
        assert_eq!(get(&keeper, "token"), found(b"two"));
    }
}

#[test]
fn a_file_that_does_not_open_is_kept() {
    let windows = FakeWindows::new();
    let keeper = windows.keeper(APP);
    put(&keeper, "token", b"one").expect("a put");
    let whole = fs::read(file(&windows.base, "token")).expect("a file");
    for (code, answer) in [
        (13, ErrorCode::Corrupt),
        (87, ErrorCode::Corrupt),
        (0x8009_000B, ErrorCode::KeyLost),
        (0x8009_0345, ErrorCode::Unavailable),
        (2, ErrorCode::Unavailable),
        (0, ErrorCode::Unavailable),
    ] {
        windows.fail_opening(Some(code));
        assert_eq!(get(&keeper, "token"), Err(answer), "{code:#x}");
        assert_eq!(keeper.look("token"), Ok(Kept::Secret), "never nothing");
        let kept = fs::read(file(&windows.base, "token")).expect("it is kept");
        assert_eq!(kept, whole);
    }
    windows.fail_opening(None);
    assert_eq!(get(&keeper, "token"), found(b"one"), "the key came back");
}

#[test]
fn a_put_that_cannot_encrypt_keeps_the_old() {
    let windows = FakeWindows::new();
    let keeper = windows.keeper(APP);
    put(&keeper, "token", b"one").expect("a put");
    for code in [13, 0x8009_000B, 0x8009_0345] {
        windows.fail_sealing(Some(code));
        let failed = put(&keeper, "token", b"two");
        assert_eq!(failed, Err(ErrorCode::Unavailable), "{code:#x}");
        assert_eq!(get(&keeper, "token"), found(b"one"));
        assert_eq!(keeper.count(), Ok(1));
    }
}

#[test]
fn unlock_says_whether_windows_encrypts() {
    let windows = FakeWindows::new();
    let keeper = windows.keeper(APP);
    let unlock = || keeper.check_ready();
    assert_eq!(unlock(), Ok(()));
    windows.fail_sealing(Some(0x8009_0345));
    assert_eq!(unlock(), Err(ErrorCode::Unavailable));
    windows.fail_sealing(None);
    windows.fail_opening(Some(0x8009_000B));
    assert_eq!(unlock(), Err(ErrorCode::Unavailable));
    windows.fail_opening(None);
    windows.change_opened(true);
    assert_eq!(unlock(), Err(ErrorCode::Unavailable), "another output");
    windows.change_opened(false);
    assert_eq!(names_in(&windows.base).len(), 0, "it writes no file");
    fs::remove_dir(&**windows.base).expect("empty");
    assert_eq!(unlock(), Err(ErrorCode::Unavailable), "no folder");
}

const MARKER: &str = "a marker in the secret";

#[test]
fn a_put_and_a_get_wipe_what_they_copy() {
    let windows = FakeWindows::new();
    let keeper = windows.keeper(APP);
    let marked = secret(MARKER.as_bytes());
    let (done, unwiped) = watch(MARKER, || keeper.put("token", &marked, ANY));
    assert_eq!((done, unwiped), (Ok(()), 0));
    let (is_there, unwiped) = watch(MARKER, || {
        keeper.get("token", ANY).is_ok_and(|found| found.is_some())
    });
    assert_eq!((is_there, unwiped), (true, 0));
}

/// The half's version is 1 and the switches are 0: the store of an app that takes any strength.
#[test]
fn unlock_over_the_wire_is_answered() {
    let windows = FakeWindows::new();
    let engine = SecureStoreEngine::new(windows.keeper(APP));
    let driver = HalfDriver::new(Arc::new(engine));
    assert_eq!(driver.call(UNLOCK, vec![1, 0]).answer(), Ok(vec![1]));
    let refused = driver.call(UNLOCK, vec![1, 2]).answer();
    assert_eq!(refused, Err(PluginError::from(ErrorCode::NoHardware)));
    let refused = driver.call(UNLOCK, vec![1, 1]).answer();
    assert_eq!(refused, Err(PluginError::from(ErrorCode::TooWeak)));
    driver.close();
    driver.wait_for_hooks();
}
