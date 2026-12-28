//! The files: their names, what a failed or a killed put leaves, and when "nothing there" is said.

use std::ffi::OsStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;
use crate::tests::folder::{TemporaryFolder, names_in};

mod processes;
#[cfg(windows)]
mod windows;

const APP: &str = "org.example.app";

/// Whole files as far as the files' code looks: the kind it knows, then anything.
const OLD: &[u8] = b"\x01\x01the old file";
const NEW: &[u8] = b"\x01\x01the new file";
const OF_A_NEWER_APP: &[u8] = b"\x02a newer file";

/// The files of `app` in `base`.
fn files_of(app: &str, base: &Path) -> BlobFiles {
    let base = base.to_owned();
    let app = AppId::new(app).expect("the id is good");
    BlobFiles::new(&app, Box::new(move || Ok(base.clone())))
}

fn files(base: &Path) -> BlobFiles {
    files_of(APP, base)
}

/// The folder of the secrets of [`APP`] in `base`, made.
fn made(base: &Path) -> PathBuf {
    let folder = base.join(APP).join("secure-store");
    fs::create_dir_all(&folder).expect("the folder is made");
    folder
}

fn read(files: &BlobFiles, name: &str) -> Result<Option<Vec<u8>>, ErrorCode> {
    files.read(name, |_| Ok(()))
}

fn found(bytes: &[u8]) -> Result<Option<Vec<u8>>, ErrorCode> {
    Ok(Some(bytes.to_vec()))
}

/// The error of a file that another program holds, with a code of Windows'.
fn held_by(code: i32) -> io::Error {
    io::Error::from_raw_os_error(code)
}

#[test]
fn a_put_then_a_get_returns_the_file() {
    let base = TemporaryFolder::new();
    let files = files(&base);
    assert_eq!(read(&files, "token"), Ok(None));
    assert_eq!(names_in(&base).len(), 0, "a get makes no folder");
    for bytes in [OLD, NEW] {
        assert_eq!(files.replace("token", bytes), Ok(()));
        assert_eq!(read(&files, "token"), found(bytes));
    }
    assert_eq!(names_in(&made(&base)), ["s-token.blob"]);
    assert_eq!(files.kind("token"), Ok(Some(Kind::Basic)));
    assert_eq!(files.delete("token"), Ok(true));
    assert_eq!(files.delete("token"), Ok(false));
    assert_eq!(read(&files, "token"), Ok(None));
}

#[test]
fn a_reserved_windows_name_works() {
    let first_parts = [
        ("con", true),
        ("prn", true),
        ("aux", true),
        ("nul", true),
        ("com0", true),
        ("com9", true),
        ("lpt0", true),
        ("lpt9", true),
        ("com", false),
        ("com10", false),
        ("comx", false),
        ("null", false),
        ("org", false),
    ];
    for (first, is_reserved) in first_parts {
        let base = TemporaryFolder::new();
        let app = format!("{first}.Example.app");
        let files = files_of(&app, &base);
        for name in ["nul", "con", "com1", "a.", "a", "a..", "-", "nul.txt"] {
            assert_eq!(files.replace(name, name.as_bytes()), Ok(()), "{name}");
        }
        for name in ["nul", "con", "com1", "a.", "a", "a..", "-", "nul.txt"] {
            // Its own bytes: no two of these names are one file.
            assert_eq!(files.count(), Ok(8));
            let folder = files.folder().expect("a folder");
            let path = folder.path.join(names::secret_file(name));
            assert_eq!(fs::read(path).ok().as_deref(), Some(name.as_bytes()));
        }
        let folder = if is_reserved { "_" } else { "" }.to_owned() + &app.to_lowercase();
        assert_eq!(names_in(&base), [folder]);
        assert_eq!(files.clear(), Ok(()));
        assert_eq!(files.count(), Ok(0));
    }
}

#[test]
fn an_id_in_another_case_opens_it() {
    let base = TemporaryFolder::new();
    files_of("Org.Example.App", &base)
        .replace("token", OLD)
        .expect("a put");
    assert_eq!(
        read(&files_of("org.EXAMPLE.app", &base), "token"),
        found(OLD)
    );
}

#[test]
fn the_longest_id_and_name_work() {
    let base = TemporaryFolder::new();
    let files = files_of(&format!("nul.{}", "a".repeat(243)), &base);
    let name = "n".repeat(64);
    assert_eq!(files.replace(&name, OLD), Ok(()));
    assert_eq!(read(&files, &name), found(OLD));
}

#[test]
fn only_our_names_are_ours() {
    let secret = |name: &str| names::is_secret(OsStr::new(name));
    for name in [
        "s-a.blob",
        "S-A.BLOB",
        "s-nul.blob",
        "s-a..blob",
        "s- .blob",
    ] {
        assert!(secret(name), "{name}");
    }
    for name in [
        "s-.blob",
        "a.blob",
        "s-a.blob.bak",
        "s-a.1-2.tmp",
        "chip.lock",
        "",
    ] {
        assert!(!secret(name), "{name}");
    }
    let writer = |name: &str| names::temporary_of(OsStr::new(name));
    assert_eq!(writer("s-token.12-0.tmp"), Some(12));
    assert_eq!(
        writer("s-a.b.4294967295-18446744073709551615.tmp"),
        Some(u32::MAX)
    );
    let others = [
        "s-token.tmp",
        "s-token.12.tmp",
        "s-token.12-.tmp",
        "s-token.-1.tmp",
        "s-token.+1-1.tmp",
        "s-token.1-1-1.tmp",
        "s-token.4294967296-1.tmp",
        "s-.1-1.tmp",
        "token.1-1.tmp",
        "s-token.1-1.tmp.blob",
    ];
    for name in others {
        assert_eq!(writer(name), None, "{name}");
    }
    let own = names::temporary_file("a.b-c", 7, 8);
    assert_eq!(writer(&own), Some(7), "what is written is read");
    assert!(!secret(&own));
}

/// The steps of a put on which it can fail.
const FAILING: [Step; 6] = [
    Step::MakeFolder,
    Step::Created,
    Step::Written,
    Step::Synced,
    Step::Open,
    Step::Rename,
];

#[test]
fn a_failed_write_keeps_the_old_value() {
    for failing in FAILING {
        let base = TemporaryFolder::new();
        files(&base).replace("token", OLD).expect("a put");
        let mut files = files(&base);
        files.on_step(move |step| {
            if step == failing {
                return Err(io::Error::from(ErrorKind::StorageFull));
            }
            Ok(())
        });
        let failed = files.replace("token", NEW);
        assert_eq!(failed, Err(ErrorCode::Io), "{failing:?}");
        assert_eq!(names_in(&made(&base)), ["s-token.blob"], "{failing:?}");
        assert_eq!(read(&super::tests::files(&base), "token"), found(OLD));
    }
}

/// On Windows nobody can take it away: `windows::nobody_takes_a_puts_file_away`.
#[cfg(not(windows))]
#[test]
fn a_temporary_file_taken_away_is_written_again() {
    for (taken, answer) in [(1, Ok(())), (2, Err(ErrorCode::Io))] {
        let base = TemporaryFolder::new();
        files(&base).replace("token", OLD).expect("a put");
        let folder = made(&base);
        let mut files = files(&base);
        let closed = AtomicUsize::new(0);
        files.on_step(move |step| {
            if step == Step::Synced && closed.fetch_add(1, Ordering::SeqCst) < taken {
                for name in names_in(&folder) {
                    if name.ends_with(".tmp") {
                        fs::remove_file(folder.join(name)).expect("it is there");
                    }
                }
            }
            Ok(())
        });
        assert_eq!(files.replace("token", NEW), answer, "taken {taken} times");
        let left = if taken == 1 { NEW } else { OLD };
        assert_eq!(read(&super::tests::files(&base), "token"), found(left));
        assert_eq!(names_in(&made(&base)), ["s-token.blob"]);
    }
}

#[test]
fn a_taken_temporary_name_is_passed_over() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    let files = files(&base);
    // Other tests count on beside this one, so the names are taken well ahead.
    let next = NEXT_TEMPORARY.load(Ordering::Relaxed);
    for count in next..next + 8 {
        let name = names::temporary_file("token", process::id(), count);
        fs::write(folder.join(name), b"left").expect("written");
    }
    assert_eq!(files.replace("token", NEW), Ok(()));
    assert_eq!(read(&files, "token"), found(NEW));
    let left = names_in(&folder);
    assert_eq!(left.len(), 9, "no other file is written into or taken away");
}

#[test]
fn a_held_file_is_tried_again() {
    let waits = usize::try_from(MAX_HELD_WAITS).expect("small");
    let steps = [Step::Open, Step::List, Step::Rename, Step::Remove];
    // Access denied, a sharing violation and a lock violation.
    for (step, code) in steps
        .into_iter()
        .flat_map(|step| [5, 32, 33].map(|code| (step, code)))
    {
        for (tries, answer) in [(waits, Ok(())), (waits + 1, Err(ErrorCode::Io))] {
            let base = TemporaryFolder::new();
            files(&base).replace("token", OLD).expect("a put");
            let mut files = files(&base);
            let count = AtomicUsize::new(0);
            files.on_step(move |at| {
                if at == step && count.fetch_add(1, Ordering::SeqCst) < tries {
                    return Err(held_by(code));
                }
                Ok(())
            });
            let done = match step {
                Step::Open => read(&files, "token").map(|file| assert!(file.is_some())),
                Step::List => files.count().map(|count| assert_eq!(count, 1)),
                Step::Rename => files.replace("token", NEW),
                _ => files.delete("token").map(|was_there| assert!(was_there)),
            };
            assert_eq!(done, answer, "{step:?}, code {code}, {tries} times");
            if answer.is_err() {
                assert_eq!(names_in(&made(&base)), ["s-token.blob"], "{step:?}");
                assert_eq!(read(&super::tests::files(&base), "token"), found(OLD));
            }
        }
    }
}

#[test]
fn another_error_is_not_tried_again() {
    let base = TemporaryFolder::new();
    files(&base).replace("token", OLD).expect("a put");
    let mut files = files(&base);
    let tries = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&tries);
    files.on_step(move |step| {
        if step == Step::Rename {
            counted.fetch_add(1, Ordering::SeqCst);
            return Err(held_by(112));
        }
        Ok(())
    });
    assert_eq!(files.replace("token", NEW), Err(ErrorCode::Io));
    assert_eq!(tries.load(Ordering::SeqCst), 1);
}

#[test]
fn the_steps_of_a_put_share_its_waits() {
    let base = TemporaryFolder::new();
    files(&base).replace("token", OLD).expect("a put");
    let mut files = files(&base);
    let looks = AtomicUsize::new(0);
    files.on_step(move |step| match step {
        Step::Open if looks.fetch_add(1, Ordering::SeqCst) < 30 => Err(held_by(32)),
        Step::Rename => Err(held_by(5)),
        _ => Ok(()),
    });
    let waited = Arc::new(Mutex::new(Vec::new()));
    let noted = Arc::clone(&waited);
    files.pause = Box::new(move |time| noted.lock().expect("no panic").push(time));
    assert_eq!(files.replace("token", NEW), Err(ErrorCode::Io));
    let all = [Duration::from_millis(50); 40];
    assert_eq!(*waited.lock().expect("no panic"), all, "2 s in all");
    // The next call has its own.
    waited.lock().expect("no panic").clear();
    assert_eq!(files.replace("token", NEW), Err(ErrorCode::Io));
    assert_eq!(waited.lock().expect("no panic").len(), 40);
}

#[test]
fn a_temporary_file_that_stays_is_said() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    let mut files = files(&base);
    let left = names::temporary_file("token", process::id(), u64::MAX);
    fs::write(folder.join(&left), OLD).expect("written");
    files.on_step(|step| {
        if step == Step::RemoveLeft {
            return Err(held_by(32));
        }
        Ok(())
    });
    assert_eq!(files.clear(), Err(ErrorCode::Io), "it holds a secret");
    assert_eq!(names_in(&folder), [left]);
}

#[test]
fn a_sweep_that_failed_is_made_again() {
    let base = TemporaryFolder::new();
    let app = base.join(APP);
    fs::create_dir(&app).expect("made");
    // No folder can be listed there.
    fs::write(app.join(FOLDER), b"").expect("written");
    let files = files(&base);
    assert!(files.kind("token").is_err());
    fs::remove_file(app.join(FOLDER)).expect("removed");
    let other = process::id().wrapping_add(1);
    let left = made(&base).join(names::temporary_file("token", other, 1));
    fs::write(&left, OLD).expect("written");
    assert_eq!(files.kind("token"), Ok(None));
    assert!(!left.exists(), "the next call looks again");
}

#[test]
fn a_long_path_is_given_as_it_stands() {
    let form = |path: &str| {
        let units: Vec<u16> = path.encode_utf16().collect();
        String::from_utf16(&names::verbatim_units(&units)).expect("text")
    };
    assert_eq!(form(r"C:\Users\a\x"), r"\\?\C:\Users\a\x");
    assert_eq!(form(r"\\server\share\x"), r"\\?\UNC\server\share\x");
    for as_it_is in [r"\\?\C:\x", r"\\?\UNC\s\x", r"\\.\C:\x", "x", "", r"C:x"] {
        assert_eq!(form(as_it_is), as_it_is);
    }
}

#[test]
fn a_put_leaves_a_newer_apps_file_alone() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    let mut files = files(&base);
    // It comes after the engine looked, while the put writes its own file.
    let place = folder.join("s-token.blob");
    files.on_step(move |step| {
        if step == Step::Synced {
            fs::write(&place, OF_A_NEWER_APP)?;
        }
        Ok(())
    });
    let refused = files.replace("token", NEW);
    assert_eq!(refused, Err(ErrorCode::UnknownVersion));
    assert_eq!(
        names_in(&folder),
        ["s-token.blob"],
        "no temporary file is left"
    );
    let there = fs::read(folder.join("s-token.blob")).expect("it is there");
    assert_eq!(there, OF_A_NEWER_APP);
    assert_eq!(files.delete("token"), Ok(true), "a delete removes it");
}

#[test]
fn a_newer_file_of_any_size_is_known() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    let files = files(&base);
    for start in [&[2][..], &[255], &[1, 2], &[1, 255]] {
        for size in [start.len() as u64, 100, 1 << 40] {
            let file = File::create(folder.join("s-token.blob")).expect("made");
            (&file).write_all(start).expect("written");
            // A file system that cannot hold a file with a hole of this size has a small one.
            let _ = file.set_len(size).or_else(|_| file.set_len(1 << 20));
            let kind = files.kind("token");
            assert_eq!(kind, Err(ErrorCode::UnknownVersion), "{start:?}, {size}");
            assert_eq!(read(&files, "token"), Err(ErrorCode::UnknownVersion));
        }
    }
}

#[test]
fn a_file_past_the_cap_is_not_read() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    let files = files(&base);
    for (size, fits) in [
        (MAX_BLOB_FILE_BYTES as u64, true),
        (MAX_BLOB_FILE_BYTES as u64 + 1, false),
        (1 << 40, false),
    ] {
        let file = File::create(folder.join("s-token.blob")).expect("made");
        (&file).write_all(&[1, 1]).expect("written");
        let _ = file.set_len(size).or_else(|_| file.set_len(1 << 20));
        let read = read(&files, "token").map(|file| file.map(|bytes| bytes.len()));
        let expected = if fits {
            Ok(Some(MAX_BLOB_FILE_BYTES))
        } else {
            Err(ErrorCode::Corrupt)
        };
        assert_eq!(read, expected, "{size} bytes");
    }
}

#[test]
fn what_is_no_file_is_corrupt() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    let files = files(&base);
    fs::create_dir(folder.join("s-token.blob")).expect("made");
    assert_eq!(read(&files, "token"), Err(ErrorCode::Corrupt));
    assert_eq!(files.replace("token", NEW), Err(ErrorCode::Io));
    assert_eq!(names_in(&folder), ["s-token.blob"]);
    #[cfg(unix)]
    {
        fs::write(folder.join("outside"), OLD).expect("written");
        std::os::unix::fs::symlink(folder.join("outside"), folder.join("s-link.blob"))
            .expect("linked");
        assert_eq!(read(&files, "link"), Err(ErrorCode::Corrupt), "a link");
        assert_eq!(files.replace("link", NEW), Ok(()), "a put replaces it");
        assert_eq!(read(&files, "link"), found(NEW));
        let outside = fs::read(folder.join("outside")).expect("there");
        assert_eq!(outside, OLD, "nothing is written through it");
    }
}

#[test]
fn nothing_there_is_said_only_when_certain() {
    let answers = |files: &BlobFiles| {
        [
            read(files, "token").map(drop),
            files.count().map(drop),
            files.delete("token").map(drop),
            files.clear(),
        ]
    };
    let base = TemporaryFolder::new();
    assert_eq!(answers(&files(&base)), [Ok(()); 4], "a new app");
    fs::create_dir(base.join(APP)).expect("made");
    assert_eq!(
        answers(&files(&base)),
        [Ok(()); 4],
        "the app's folder alone"
    );

    let doubt = [Err(ErrorCode::Unavailable); 4];
    let missing = files(&base.join("missing"));
    assert_eq!(answers(&missing), doubt, "the user's folder is gone");
    assert_eq!(missing.check_base(), Err(ErrorCode::Unavailable));
    let unknown = AppId::new(APP).expect("good");
    let unknown = BlobFiles::new(&unknown, Box::new(|| Err(ErrorCode::Unavailable)));
    assert_eq!(answers(&unknown), doubt, "Windows does not say where it is");
    assert_eq!(unknown.replace("token", NEW), Err(ErrorCode::Unavailable));
    #[cfg(unix)]
    {
        // As a junction to a drive that is not there.
        let gone = base.join("gone");
        std::os::unix::fs::symlink(gone, base.join(APP).join(FOLDER)).expect("linked");
        assert_eq!(answers(&files(&base)), doubt, "a link to nothing");
    }
}

#[test]
fn clear_removes_every_file() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    let files = files(&base);
    // The first call's clean-up leaves a temporary file of this process.
    let own = names::temporary_file("a", process::id(), u64::MAX);
    let ours = [
        "s-a.blob",
        "S-B.BLOB",
        "s-A name that no app of today has.blob",
        &own,
    ];
    for name in ours.iter().chain(&["chip.lock", "notes.txt"]) {
        fs::write(folder.join(name), OF_A_NEWER_APP).expect("written");
    }
    assert_eq!(files.count(), Ok(3));
    assert_eq!(files.clear(), Ok(()));
    assert_eq!(names_in(&folder), ["chip.lock", "notes.txt"]);
}

#[test]
fn a_clear_goes_on_past_a_failure() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    for name in ["s-a.blob", "s-b.blob", "s-c.blob"] {
        fs::write(folder.join(name), OLD).expect("written");
    }
    let mut files = files(&base);
    let first = AtomicBool::new(true);
    files.on_step(move |step| {
        if step == Step::Remove && first.swap(false, Ordering::SeqCst) {
            return Err(io::Error::from(ErrorKind::Other));
        }
        Ok(())
    });
    assert_eq!(
        files.clear(),
        Err(ErrorCode::Io),
        "one is left, and it says so"
    );
    assert_eq!(names_in(&folder).len(), 1);
    assert_eq!(files.clear(), Ok(()));
    assert_eq!(names_in(&folder).len(), 0);
}

#[test]
fn a_clear_waits_so_often_in_all() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    for name in ["s-a.blob", "s-b.blob", "s-c.blob"] {
        fs::write(folder.join(name), OLD).expect("written");
    }
    let mut files = files(&base);
    let tries = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&tries);
    files.on_step(move |step| {
        if step == Step::Remove {
            counted.fetch_add(1, Ordering::SeqCst);
            return Err(held_by(32));
        }
        Ok(())
    });
    assert_eq!(files.clear(), Err(ErrorCode::Io));
    let waits = usize::try_from(MAX_HELD_WAITS).expect("small");
    assert_eq!(tries.load(Ordering::SeqCst), waits + 3);
    assert_eq!(names_in(&folder).len(), 3);
}

#[test]
fn the_first_call_sweeps_and_no_later_one() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    let other = process::id().wrapping_add(1);
    let left = |count| folder.join(names::temporary_file("token", other, count));
    let own = names::temporary_file("token", process::id(), u64::MAX);
    fs::write(left(1), OLD).expect("written");
    fs::write(folder.join(&own), OLD).expect("written");
    fs::write(folder.join("s-token.blob"), OLD).expect("written");
    let files = files(&base);
    assert_eq!(files.kind("token"), Ok(Some(Kind::Basic)));
    let kept = ["s-token.blob".to_owned(), own];
    let mut there = names_in(&folder);
    there.sort_by_key(|name| name.ends_with(".tmp"));
    assert_eq!(there, kept, "another half of this process may be writing");
    fs::write(left(2), OLD).expect("written");
    assert_eq!(files.kind("token"), Ok(Some(Kind::Basic)));
    assert!(left(2).exists(), "one sweep in a run");
}

#[test]
fn a_delete_removes_what_a_killed_put_left() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    let files = files(&base);
    // The sweep of this run is over before the other process dies.
    assert_eq!(files.kind("token"), Ok(None));
    let other = process::id().wrapping_add(1);
    let left = names::temporary_file("token", other, 1);
    let kept = [
        "s-token.blob.tmp".to_owned(),
        names::temporary_file("token", process::id(), u64::MAX),
        // Those of three other secrets, one with a name that ends like a temporary file's.
        names::temporary_file("token.a", other, 1),
        names::temporary_file("a.token", other, 1),
        names::temporary_file("token.1-2", other, 1),
        "s-other.blob".to_owned(),
    ];
    for name in kept.iter().chain([&left]) {
        fs::write(folder.join(name), OLD).expect("written");
    }
    let mut kept = kept.to_vec();
    kept.sort();
    let there = || {
        let mut names = names_in(&folder);
        names.sort();
        names
    };
    assert_eq!(files.delete("token"), Ok(false), "no put of it ended");
    assert_eq!(there(), kept);
    fs::write(folder.join(&left), OLD).expect("written");
    fs::write(folder.join("s-token.blob"), OLD).expect("written");
    assert_eq!(files.delete("token"), Ok(true));
    assert_eq!(there(), kept);
}

#[test]
fn a_delete_says_what_it_could_not_remove() {
    // A file that is held is another process's put, which goes on; another error is said.
    for (code, answer) in [(32, Ok(true)), (112, Err(ErrorCode::Io))] {
        let base = TemporaryFolder::new();
        let folder = made(&base);
        let mut files = files(&base);
        assert_eq!(files.replace("token", OLD), Ok(()));
        let other = process::id().wrapping_add(1);
        let left = names::temporary_file("token", other, 1);
        fs::write(folder.join(&left), NEW).expect("written");
        let tries = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&tries);
        files.on_step(move |step| {
            if step == Step::RemoveLeft {
                counted.fetch_add(1, Ordering::SeqCst);
                return Err(held_by(code));
            }
            Ok(())
        });
        assert_eq!(files.delete("token"), answer, "code {code}");
        assert_eq!(tries.load(Ordering::SeqCst), 1, "it is not waited for");
        assert_eq!(names_in(&folder), [left], "the secret itself is gone");
    }
}

#[test]
fn a_put_calls_its_steps_in_order() {
    let base = TemporaryFolder::new();
    let mut files = files(&base);
    let steps = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&steps);
    files.on_step(move |step| {
        seen.lock().expect("no panic").push(step);
        Ok(())
    });
    files.replace("token", NEW).expect("a put");
    let steps = steps.lock().expect("no panic").clone();
    assert_eq!(
        steps,
        [
            Step::MakeFolder,
            Step::Created,
            Step::Written,
            Step::Synced,
            Step::Open,
            Step::Rename,
            Step::Renamed
        ]
    );
}
