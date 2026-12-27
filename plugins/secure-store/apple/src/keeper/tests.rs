//! The keeper on a fake iPhone, Mac and simulator: which app it is, what it says of the protection,
//! and where the first-run rule comes.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::{
    ErrorCode, Hardware, Kept, KeptIn, KeyHolder, Readers, SecretKeeper, Strength,
};

use super::KeychainKeeper;
use crate::bundle::BundleFacts;
use crate::tests::ask;
use crate::tests::fake::{BUNDLE_ID, Device, Item, Process, SERVICE, app_bundle};

const NAME: &str = "token";
const ANY: Strength = Strength::any_strength();

fn secret() -> Secret {
    Secret::new(b"a secret".to_vec().into())
}

/// Each call that touches the system, `unlock` aside: only the engine makes its cancel.
fn every_call(keeper: &KeychainKeeper) -> [Option<ErrorCode>; 7] {
    [
        keeper.security(ANY).err(),
        keeper.look(NAME).err(),
        keeper.count().err(),
        keeper.put(NAME, &secret(), ANY).err(),
        keeper.get(NAME, ANY).err(),
        keeper.delete(NAME).err(),
        keeper.clear().err(),
    ]
}

#[test]
fn a_device_keeps_secrets_in_hardware() {
    for process in [Process::on_an_iphone, Process::on_a_mac] {
        let keeper = process(&Device::new()).keeper();
        assert_eq!(keeper.readers(), Readers::ThisApp);
        assert_eq!(keeper.has_hardware(), Ok(Hardware::Here));
        assert_eq!(keeper.security(ANY), Ok(KeyHolder::SecureEnclave));
        assert_eq!(keeper.put(NAME, &secret(), ANY), Ok(()));
        let found = keeper.get(NAME, ANY).expect("a get").expect("it is there");
        assert_eq!(found.kept_in(), KeptIn::Hardware);
        assert_eq!(found.secret().expose(), b"a secret");
        assert_eq!(keeper.look(NAME), Ok(Kept::Secret));
    }
}

#[test]
fn the_simulator_says_any_program_can_read() {
    let keeper = Process::in_the_simulator(&Device::new()).keeper();
    assert_eq!(keeper.readers(), Readers::AnyProgramOfTheUser);
    assert_eq!(keeper.security(ANY), Ok(KeyHolder::Unknown));
}

#[test]
fn the_simulator_has_no_hardware() {
    let keeper = Process::in_the_simulator(&Device::new()).keeper();
    assert_eq!(keeper.has_hardware(), Ok(Hardware::CertainlyNone));
    keeper.put(NAME, &secret(), ANY).expect("a put");
    let found = keeper.get(NAME, ANY).expect("a get").expect("it is there");
    assert_eq!(found.kept_in(), KeptIn::Software);
}

/// Its folder has no marker, so the rule would erase the app's items.
#[test]
fn an_app_extension_is_refused_before_the_first_run_rule() {
    let by_path = || BundleFacts {
        path: "/private/var/containers/Bundle/Application/X/App.app/PlugIns/Share.appex".to_owned(),
        ..app_bundle()
    };
    let by_plist = || BundleFacts {
        declares_an_extension: true,
        ..app_bundle()
    };
    let bundles: [fn() -> BundleFacts; 2] = [by_path, by_plist];
    for bundle in bundles {
        let device = Device::new().holding(&[Item::of(SERVICE, NAME, b"the app's")]);
        let keeper = Process::on_an_iphone(&device).keeper_in(bundle);
        assert_eq!(every_call(&keeper), [Some(ErrorCode::Unavailable); 7]);
        assert_eq!(keeper.has_hardware(), Err(ErrorCode::Unavailable));
        assert!(device.steps().is_empty(), "the system was asked");
        assert_eq!(device.kept()[NAME], b"the app's");
    }
}

#[test]
fn an_app_with_no_id_is_refused() {
    for identifier in [None, Some(String::new())] {
        let device = Device::new();
        let keeper = Process::on_an_iphone(&device).keeper_in(move || BundleFacts {
            identifier: identifier.clone(),
            ..app_bundle()
        });
        assert_eq!(every_call(&keeper), [Some(ErrorCode::Unavailable); 7]);
        assert!(device.steps().is_empty(), "the system was asked");
    }
}

#[test]
fn an_app_with_a_like_name_is_no_extension() {
    let bundle = BundleFacts {
        path: "/Applications/My.appex.app".to_owned(),
        ..app_bundle()
    };
    assert!(bundle.service().is_some());
}

#[test]
fn the_bundle_is_read_once() {
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&reads);
    let keeper = Process::on_an_iphone(&Device::new()).keeper_in(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        app_bundle()
    });
    assert_eq!(reads.load(Ordering::SeqCst), 0, "before the first call");
    assert_eq!(every_call(&keeper), [None; 7]);
    assert_eq!(reads.load(Ordering::SeqCst), 1);
}

#[test]
fn an_unsigned_app_hears_it_from_every_call() {
    let device = Device::new();
    device.state().is_unsigned = true;
    for process in [Process::on_an_iphone, Process::on_a_mac] {
        let keeper = process(&device).keeper();
        assert_eq!(every_call(&keeper), [Some(ErrorCode::NotSigned); 7]);
    }
}

#[test]
fn a_mac_erases_nothing_on_a_new_install() {
    let device = Device::new().holding(&[Item::of(SERVICE, NAME, b"kept")]);
    let keeper = Process::on_a_mac(&device).keeper();
    let found = keeper.get(NAME, ANY).expect("a get").expect("it is there");
    assert_eq!(found.secret().expose(), b"kept");
    assert_eq!(device.steps(), ["read"], "no step of the folder's");
}

/// The app's native Mac build keeps its secrets in the same keychain under the same service, and
/// this app has a folder of its own, where no marker is.
#[test]
fn an_iphone_app_on_a_mac_erases_nothing() {
    let device = Device::new().holding(&[Item::of(SERVICE, NAME, b"the Mac app's")]);
    let keeper = Process::of_an_iphone_app_on_a_mac(&device).keeper();
    let found = keeper.get(NAME, ANY).expect("a get").expect("it is there");
    assert_eq!(found.secret().expose(), b"the Mac app's");
    assert_eq!(keeper.put("another", &secret(), ANY), Ok(()));
    assert_eq!(
        device.steps(),
        ["read", "update", "add"],
        "no step of the rule"
    );
    let beside = Process::on_a_mac(&device).keeper();
    assert_eq!(beside.count(), Ok(2), "they share their items");
}

/// The rule comes before each call's own question, whichever call is the first.
#[test]
fn every_first_call_runs_the_rule() {
    type Call = fn(&KeychainKeeper) -> bool;
    let calls: [(&str, Call); 7] = [
        ("update", |keeper| keeper.security(ANY).is_ok()),
        ("find", |keeper| keeper.look(NAME) == Ok(Kept::Nothing)),
        ("count", |keeper| keeper.count() == Ok(0)),
        ("update", |keeper| keeper.put(NAME, &secret(), ANY).is_ok()),
        ("read", |keeper| {
            keeper.get(NAME, ANY).is_ok_and(|found| found.is_none())
        }),
        ("delete", |keeper| keeper.delete(NAME) == Ok(false)),
        ("delete", |keeper| keeper.clear().is_ok()),
    ];
    for (own_step, call) in calls {
        let device = Device::new().holding(&[Item::of(SERVICE, NAME, b"an old install's")]);
        let keeper = Process::on_an_iphone(&device).keeper();
        assert!(call(&keeper), "{own_step}");
        let rule = [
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
        let steps = device.steps();
        assert_eq!(steps[..9], rule);
        let own = usize::from(own_step == "update" && steps[9] == "open marker");
        assert_eq!(steps[9 + own], own_step);
        assert!(
            !device.state().asked[1].1.contains_key("Account"),
            "every item"
        );
    }
}

/// Only the engine makes an `unlock`'s cancel, so this one goes through a half.
#[test]
fn an_unlock_runs_the_rule_too() {
    use framebind_plugin_secure_store::platform::{SecureStoreEngine, UNLOCK};

    let device = Device::new().holding(&[Item::of(SERVICE, NAME, b"an old install's")]);
    let engine = SecureStoreEngine::new(Process::on_an_iphone(&device).keeper());
    // Version 1, no switch.
    assert_eq!(ask(&engine, UNLOCK, vec![1, 0]), Ok(vec![1]));
    assert!(device.kept().is_empty());
    assert_eq!(device.steps().last(), Some(&"update"));
}

#[test]
fn the_service_holds_the_bundle_id() {
    let service = app_bundle().service().expect("an app with an id");
    assert!(SERVICE.starts_with(BUNDLE_ID));
    let query = crate::items::Query::every(&service);
    assert_eq!(
        crate::tests::fake::in_words(query.pairs())["Service"],
        SERVICE
    );
}
