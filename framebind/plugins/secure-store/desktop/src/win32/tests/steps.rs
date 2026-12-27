//! Single steps for a script that works with a second user of the machine and with changed
//! passwords. The script starts this test binary as that user, tells it by a variable what to do,
//! and reads its notes: Windows' codes as numbers, never a name, a path or a value.

use std::env;
use std::path::Path;

use super::super::dpapi::known_folder;
use super::*;
use crate::SecureStoreHalf;

/// The steps, split by `;`: `folder`, `store <file>`, `open <file>`, `read`, `clear`. Without it
/// the test does nothing. A step that cannot be made notes `COULD NOT`, which the script takes for
/// a failure and never for an answer.
const STEPS: &str = "FRAMEBIND_STORE_STEPS";

/// The app whose secrets the steps keep, in the user's real folder.
const APP: &str = "org.example.securestoreprobe";

fn system_keeper() -> BlobKeeper {
    let app = AppId::new(APP).expect("the id is good");
    BlobKeeper::new(app, Box::new(local_app_data), Box::new(Dpapi))
}

/// Notes what Windows says of the user's folder, whether files can be made in it, and whether it
/// lies in what the two variables name.
fn folder() {
    let base = match known_folder() {
        Ok(base) => base,
        Err(code) => {
            return note(&format!(
                "step folder: COULD NOT, Windows says {code:#010x}"
            ));
        }
    };
    let lies_in = |name| env::var_os(name).is_some_and(|within| base.starts_with(within));
    let probe = base.join("framebind-secure-store-probe");
    let is_made = fs::write(&probe, b"").map_err(|error| error.raw_os_error());
    let _ = fs::remove_file(&probe);
    let state = match is_made {
        Ok(()) => "files can be made there".to_owned(),
        Err(code) => format!("COULD NOT make a file there, {code:?}"),
    };
    let (profile, local) = (lies_in("USERPROFILE"), lies_in("LOCALAPPDATA"));
    note(&format!(
        "step folder: {state}, in USERPROFILE={profile}, in LOCALAPPDATA={local}"
    ));
}

/// Stores the secret and copies its file to `copy`.
fn store(copy: &Path) {
    let put = system_keeper().put("token", &secret(&vector_secret()), Strength::any_strength());
    let Ok(base) = known_folder() else {
        return note("step store: COULD NOT, no folder");
    };
    let file = base.join(APP).join("secure-store").join("s-token.blob");
    match fs::copy(file, copy).map_err(|error| error.raw_os_error()) {
        Ok(bytes) => note(&format!("step store: {put:?}, copied {bytes}")),
        Err(code) => note(&format!("step store: {put:?}, COULD NOT copy, {code:?}")),
    }
}

/// Opens a copied file: Windows' own code, then the store's answer.
fn open(copy: &Path) {
    let file = match fs::read(copy) {
        Ok(file) if file.len() > 6 => file,
        Ok(_) => return note("step open: COULD NOT, the copy is cut"),
        Err(error) => {
            let code = error.raw_os_error();
            return note(&format!("step open: COULD NOT, no copy, {code:?}"));
        }
    };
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
            None if step == "folder" => folder(),
            None if step == "read" => read(),
            None if step == "clear" => note(&format!("step clear: {:?}", system_keeper().clear())),
            _ => panic!("no such step"),
        }
    }
}
