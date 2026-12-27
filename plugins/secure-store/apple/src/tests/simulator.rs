//! The half as a real app has it: the main bundle, the app's own folder and the real keychain. This
//! test program is itself the app, and `tests/simulator/run.sh` installs it, starts it once for
//! each step, and does between two of them what a test cannot: an update, an uninstall, a closed
//! file.

use framebind_core::plugin::{PluginError, Writer};
use framebind_plugin_secure_store::platform::{CLEAR, ErrorCode, GET, PUT};

use super::ask;
use crate::SecureStoreHalf;
use crate::first_run::folder::application_support;
use crate::items::{Keychain, Query, Status};
use crate::keychain::SystemKeychain;

const NAME: &str = "dev.framebind.test.token";
const SECRET: &[u8] = b"a test secret";

/// Version 1 of a request, with no switch.
fn request() -> Writer {
    let mut w = Writer::new();
    w.u8(1);
    w.u8(0);
    w.str(NAME);
    w
}

fn get(half: &SecureStoreHalf) -> Result<Vec<u8>, PluginError> {
    ask(half, GET, request().finish())
}

fn put(half: &SecureStoreHalf) -> Result<Vec<u8>, PluginError> {
    let mut w = request();
    w.bytes(SECRET);
    ask(half, PUT, w.finish())
}

fn found() -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1);
    w.u8(1);
    w.bytes(SECRET);
    w.finish()
}

/// What the keychain holds, asked for past the half and its rule.
fn is_in_the_keychain() -> bool {
    let service = crate::bundle::main_bundle().service().expect("an app");
    match SystemKeychain.find(&Query::one(&service, NAME)) {
        Status::SUCCESS => true,
        Status::ITEM_NOT_FOUND => false,
        status => panic!("the keychain says {status:?}"),
    }
}

#[test]
#[ignore = "needs this program as an app in a simulator: tests/simulator/run.sh"]
fn a_real_app_does_its_step() {
    const DONE: &[u8] = &[1];
    const NONE: &[u8] = &[1, 0];
    let half = SecureStoreHalf::new();
    let step = std::env::var("FRAMEBIND_STORE_STEP").expect("run.sh names the step");
    match step.as_str() {
        // The first start of an install.
        "new" => {
            assert_eq!(get(&half).as_deref(), Ok(NONE));
            assert_eq!(put(&half).as_deref(), Ok(DONE));
            assert_eq!(get(&half), Ok(found()));
        }
        // A later start, and the first one after an update.
        "kept" => assert_eq!(get(&half), Ok(found())),
        // What the system left of an app that was deleted.
        "left" => assert!(is_in_the_keychain()),
        // The marker cannot be opened.
        "closed" => {
            let refused = PluginError::from(ErrorCode::Io);
            assert_eq!(get(&half).as_ref(), Err(&refused));
            assert_eq!(put(&half).as_ref(), Err(&refused));
            assert!(is_in_the_keychain(), "it was erased");
        }
        // The app empties its folder while it runs, and stores once more.
        "emptied" => {
            assert_eq!(put(&half).as_deref(), Ok(DONE));
            let folder = application_support().expect("the app's folder");
            std::fs::remove_dir_all(folder).expect("the folder goes");
            assert_eq!(put(&half).as_deref(), Ok(DONE));
        }
        "cleared" => {
            assert_eq!(ask(&half, CLEAR, vec![1]).as_deref(), Ok(DONE));
            assert!(!is_in_the_keychain());
        }
        step => panic!("no step {step}"),
    }
}
