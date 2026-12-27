//! Windows' real encryption, digest, folder and calls on a file. Only Windows runs these.

use std::cell::Cell;
use std::fs;
use std::sync::Arc;

use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::{ErrorCode, Kept, SecretKeeper, Strength};
use framebind_test::free_spy::watch;

use super::dpapi::{Dpapi, local_app_data};
use super::files;
use crate::app_id::AppId;
use crate::blob::tests::{OWNER, fixed, vector_secret};
use crate::blob::{self, Owner, Protector, codes};
use crate::blob_keeper::BlobKeeper;
use crate::tests::folder::TemporaryFolder;
use crate::tests::notes::note;

mod steps;

thread_local! {
    /// The blocks of Windows' that this thread freed, and those with a byte left in them.
    static FREED: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}

/// What each block holds right before it is freed.
pub(super) fn before_free(bytes: &[u8]) {
    let (blocks, unwiped) = FREED.get();
    let is_unwiped = bytes.iter().any(|byte| *byte != 0);
    FREED.set((blocks + 1, unwiped + u32::from(is_unwiped)));
}

fn secret(bytes: &[u8]) -> Secret {
    Secret::new(bytes.to_vec().into())
}

/// A keeper of the app `app` with real encryption, its files in `base`.
fn keeper(app: &str, base: &Arc<TemporaryFolder>) -> BlobKeeper {
    let base = Arc::clone(base);
    let find_base = Box::new(move || Ok(base.to_path_buf()));
    let app = AppId::new(app).expect("the id is good");
    BlobKeeper::new(app, find_base, Box::new(Dpapi))
}

#[test]
fn windows_gives_the_fixed_digest() {
    let digest = Dpapi.sha256(&fixed("digest-input")).expect("a digest");
    assert_eq!(digest.as_slice(), fixed("digest"));
}

#[test]
fn what_is_encrypted_is_the_fixed_vector() {
    let file = blob::seal(&Dpapi, OWNER, &secret(&vector_secret())).expect("sealed");
    assert_eq!(file[..2], [1, 1]);
    let sealed = &file[6..];
    assert_eq!(
        file[2..6],
        u32::try_from(sealed.len()).expect("short").to_le_bytes()
    );
    let plain = Dpapi
        .unprotect(sealed, &fixed("entropy"))
        .expect("it opens");
    assert_eq!(plain.as_slice(), fixed("plain"));
    let read = blob::open(&Dpapi, OWNER, &file).expect("it opens");
    assert_eq!(read.expose(), vector_secret());
    note(&format!("added={} bytes", sealed.len() - plain.len()));
    let again = blob::seal(&Dpapi, OWNER, &secret(&vector_secret())).expect("sealed");
    assert_ne!(again, file, "each file is another one");
}

#[test]
fn another_entropy_opens_nothing() {
    let sealed = Dpapi.protect(b"plain", b"one").expect("sealed");
    for entropy in [b"two".as_slice(), b"on", b"one\0", b""] {
        let code = Dpapi.unprotect(&sealed, entropy).expect_err("refused");
        note(&format!("wrong entropy: {code:#x}"));
        assert_eq!(code, codes::INVALID_DATA);
    }
}

/// The places in `places`, in runs: `10..=25`.
fn runs(places: &[usize]) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &at in places {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 >= at => *last = at,
            _ => runs.push((at, at)),
        }
    }
    let shown: Vec<String> = runs.iter().map(|(a, b)| format!("{a}..={b}")).collect();
    shown.join(", ")
}

/// Every bit of a whole file, changed alone. **Windows' check leaves out some bytes at the start of
/// its own block,** so such a file can open. What it opens as is the secret that was stored, and
/// for no other name and no other app.
#[test]
fn a_changed_file_gives_no_wrong_secret() {
    let bytes = vector_secret();
    let whole = blob::seal(&Dpapi, OWNER, &secret(&bytes)).expect("sealed");
    let others = [
        Owner {
            name: "other",
            ..OWNER
        },
        Owner {
            app: "com.example.other",
            ..OWNER
        },
    ];
    let (mut opened, mut in_part) = (Vec::new(), Vec::new());
    let mut answers = Vec::new();
    for at in 0..whole.len() {
        let mut opens = 0;
        for bit in 0..8 {
            let mut file = whole.clone();
            file[at] ^= 1 << bit;
            match blob::open(&Dpapi, OWNER, &file) {
                Ok(found) => {
                    assert_eq!(found.expose(), bytes, "byte {at}, bit {bit}");
                    opens += 1;
                }
                Err(answer) if answers.contains(&answer) => {}
                Err(answer) => {
                    note(&format!("byte {at}, bit {bit} changed: {answer:?}"));
                    answers.push(answer);
                }
            }
            for other in others {
                let read = blob::open(&Dpapi, other, &file);
                assert!(read.is_err(), "byte {at}, bit {bit}, for another owner");
            }
        }
        match opens {
            0 => {}
            8 => opened.push(at),
            _ => in_part.push(at),
        }
    }
    note(&format!(
        "of {} bytes these can be changed and the same secret opens: {}; with some bits: {}",
        whole.len(),
        runs(&opened),
        runs(&in_part)
    ));
    let first = opened.iter().chain(&in_part).min();
    assert!(first.is_none_or(|at| *at >= 6), "our own bytes are checked");
}

/// Those bytes all changed at once, and each set to the largest and the smallest value.
#[test]
fn a_file_with_another_start_is_safe() {
    let bytes = vector_secret();
    let whole = blob::seal(&Dpapi, OWNER, &secret(&bytes)).expect("sealed");
    for value in [0, 0xFF] {
        for len in 1..=whole.len() - 6 {
            let mut file = whole.clone();
            file[6..6 + len].fill(value);
            if let Ok(found) = blob::open(&Dpapi, OWNER, &file) {
                assert_eq!(found.expose(), bytes, "{len} bytes of {value}");
            }
            // The provider's id alone, which stands behind the version's 4 bytes.
            let mut file = whole.clone();
            file[10..10 + len.min(16)].fill(value);
            if let Ok(found) = blob::open(&Dpapi, OWNER, &file) {
                assert_eq!(found.expose(), bytes, "{len} bytes of {value}");
            }
        }
    }
}

#[test]
fn a_cut_file_never_opens() {
    let whole = blob::seal(&Dpapi, OWNER, &secret(b"plain")).expect("sealed");
    for len in 0..whole.len() {
        let answer = blob::open(&Dpapi, OWNER, &whole[..len]).err();
        assert_eq!(answer, Some(ErrorCode::Corrupt), "cut at {len}");
    }
}

#[test]
fn trailing_bytes_never_open() {
    let whole = blob::seal(&Dpapi, OWNER, &secret(b"plain")).expect("sealed");
    let longer = [whole.as_slice(), &[0]].concat();
    let answer = blob::open(&Dpapi, OWNER, &longer).err();
    assert_eq!(answer, Some(ErrorCode::Corrupt));
    // What Windows itself says, with nothing of ours around it.
    let sealed = [&whole[6..], &[0; 9]].concat();
    let entropy = [
        b"framebind.secure_store\0\x01\x01\x0f\0com.example.app".as_slice(),
        b"\x05\0token",
    ];
    match Dpapi.unprotect(&sealed, &entropy.concat()) {
        Ok(_) => note("trailing bytes: Windows opens it all the same"),
        Err(code) => note(&format!("trailing bytes: Windows refuses with {code:#x}")),
    }
}

#[test]
fn the_opened_block_is_wiped_before_its_free() {
    let sealed = Dpapi.protect(b"plain", b"entropy").expect("sealed");
    assert_eq!(FREED.replace((0, 0)), (1, 0), "the encrypted one too");
    let opened = Dpapi.unprotect(&sealed, b"entropy").expect("it opens");
    assert_eq!(opened.as_slice(), b"plain");
    assert_eq!(FREED.replace((0, 0)), (1, 0));
    assert!(Dpapi.unprotect(&sealed, b"another").is_err());
    assert_eq!(FREED.get(), (0, 0), "a failure gives no block");
}

#[test]
fn an_empty_value_goes_round() {
    let sealed = Dpapi.protect(b"", b"entropy").expect("sealed");
    let opened = Dpapi.unprotect(&sealed, b"entropy").expect("it opens");
    assert_eq!(opened.len(), 0);
}

const MARKER: &str = "a marker in the secret";

#[test]
fn a_put_and_a_get_wipe_what_they_copy() {
    let base = Arc::new(TemporaryFolder::new());
    let keeper = keeper("org.example.app", &base);
    let marked = secret(MARKER.as_bytes());
    let any = Strength::any_strength();
    let (done, unwiped) = watch(MARKER, || keeper.put("token", &marked, any));
    assert_eq!((done, unwiped), (Ok(()), 0));
    let (is_there, unwiped) = watch(MARKER, || {
        keeper.get("token", any).is_ok_and(|found| found.is_some())
    });
    assert_eq!((is_there, unwiped), (true, 0));
}

#[test]
fn a_reserved_id_keeps_its_secrets() {
    let any = Strength::any_strength();
    for app in ["nul.example.app", "com1.example.app", "con.a"] {
        let base = Arc::new(TemporaryFolder::new());
        let keeper = keeper(app, &base);
        for name in ["nul", "a", "a.", "com1", "con.txt"] {
            assert_eq!(keeper.look(name), Ok(Kept::Nothing), "{app}, {name}");
            let bytes = secret(name.as_bytes());
            assert_eq!(keeper.put(name, &bytes, any), Ok(()), "{app}, {name}");
        }
        for name in ["nul", "a", "a.", "com1", "con.txt"] {
            let found = keeper.get(name, any).expect("read").expect("there");
            assert_eq!(found.secret().expose(), name.as_bytes(), "{app}");
        }
        assert_eq!(keeper.count(), Ok(5));
        assert!(fs::metadata(base.join(format!("_{app}"))).is_ok_and(|it| it.is_dir()));
    }
}

#[test]
fn windows_names_the_users_folder() {
    let folder = local_app_data().expect("a folder");
    assert!(folder.is_absolute());
    assert!(folder.is_dir());
    assert!(folder.ends_with("Local"), "the one that does not roam");
}

#[test]
fn a_file_is_renamed_and_deleted_by_its_handle() {
    let folder = TemporaryFolder::new();
    let (first, second) = (folder.join("first"), folder.join("second"));
    let file = files::create(&first).expect("made");
    assert!(files::create(&first).is_err(), "it is there already");
    files::rename(&file, &second).expect("renamed");
    assert!(!first.exists() && second.exists());
    files::delete(&file).expect("deleted");
    drop(file);
    assert!(!second.exists());
}

/// Notes which variables Windows finds the folder through: each child of this test has other ones.
#[test]
fn another_environment_is_noted() {
    let elsewhere = TemporaryFolder::new();
    let local = elsewhere.join("AppData").join("Local");
    fs::create_dir_all(&local).expect("made");
    let profile = ("USERPROFILE", elsewhere.to_path_buf());
    let local = ("LOCALAPPDATA", local);
    for set in [
        vec![profile.clone()],
        vec![local.clone()],
        vec![profile, local],
    ] {
        let names: Vec<&str> = set.iter().map(|(name, _)| *name).collect();
        note(&format!(
            "set elsewhere for one child: {}",
            names.join(", ")
        ));
        let output = std::process::Command::new(std::env::current_exe().expect("this program"))
            .args(["--ignored", "--exact"])
            .arg("win32::tests::steps::a_script_is_told_the_codes")
            .env("FRAMEBIND_STORE_STEPS", "folder")
            .envs(set)
            .output()
            .expect("the child runs");
        assert!(output.status.success(), "{output:?}");
    }
}
