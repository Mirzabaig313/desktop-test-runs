//! Single steps for a script that works with a second user of the machine and with changed
//! passwords. The script starts this test binary as that user, tells it by a variable what to do,
//! and reads its notes: Windows' codes as numbers, never a name, a path or a value.

use std::env;
use std::path::Path;

use super::*;
use crate::SecureStoreHalf;

/// The steps, split by `;`: `store <file>`, `open <file>`, `read`, `clear`. Without it the test
/// does nothing.
const STEPS: &str = "FRAMEBIND_STORE_STEPS";

/// The app whose secrets the steps keep, in the user's real folder.
const APP: &str = "org.example.securestoreprobe";

fn system_keeper() -> BlobKeeper {
    let app = AppId::new(APP).expect("the id is good");
    BlobKeeper::new(app, Box::new(local_app_data), Box::new(Dpapi))
}

/// Stores the secret and copies its file to `copy`.
fn store(copy: &Path) {
    let put = system_keeper().put("token", &secret(&vector_secret()), Strength::any_strength());
    let base = local_app_data().expect("a folder");
    let file = base.join(APP).join("secure-store").join("s-token.blob");
    let copied = fs::copy(file, copy).map(|bytes| bytes.to_string());
    note(&format!(
        "step store: {put:?}, copied {}",
        copied.unwrap_or("nothing".to_owned())
    ));
}

/// Opens a copied file: Windows' own code, then the store's answer.
fn open(copy: &Path) {
    let file = fs::read(copy).expect("the copy can be read");
    let entropy = [
        b"framebind.secure_store\0\x01\x01\x1c\0".as_slice(),
        APP.as_bytes(),
        b"\x05\0token",
    ];
    let code = match Dpapi.unprotect(&file[6..], &entropy.concat()) {
        Ok(_) => "opens".to_owned(),
        Err(code) => format!("{code:#010x}"),
    };
    let owner = blob::Owner {
        app: APP,
        name: "token",
    };
    let answer = match blob::open(&Dpapi, owner, &file) {
        Ok(found) if found.expose() == vector_secret() => "the secret".to_owned(),
        Ok(_) => "ANOTHER SECRET".to_owned(),
        Err(answer) => format!("{answer:?}"),
    };
    note(&format!("step open: Windows {code}, the store {answer}"));
}

/// Reads the secret as an app does.
fn read() {
    let answer = match system_keeper().get("token", Strength::any_strength()) {
        Ok(Some(found)) if found.secret().expose() == vector_secret() => "the secret".to_owned(),
        Ok(Some(_)) => "ANOTHER SECRET".to_owned(),
        Ok(None) => "None".to_owned(),
        Err(answer) => format!("{answer:?}"),
    };
    note(&format!("step read: {answer}"));
}

#[test]
#[ignore = "works on the user's own folder when FRAMEBIND_STORE_STEPS holds its steps"]
fn a_script_is_told_the_codes() {
    assert_eq!(APP.len(), 0x1c, "the length in the entropy above");
    let half = SecureStoreHalf::new(APP).expect("the id is good");
    note(&format!("step half: {half:?}"));
    let steps = env::var(STEPS).unwrap_or_default();
    for step in steps.split(';').map(str::trim).filter(|it| !it.is_empty()) {
        match step.split_once(' ') {
            Some(("store", copy)) => store(Path::new(copy)),
            Some(("open", copy)) => open(Path::new(copy)),
            None if step == "read" => read(),
            None if step == "clear" => note(&format!("step clear: {:?}", system_keeper().clear())),
            _ => panic!("no such step"),
        }
    }
}
