//! What only Windows does: a file that another program holds, by the sharing it was opened with.

use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;

use super::*;
use crate::tests::notes::note;

/// `FILE_SHARE_READ`, and all three ways to share.
const SHARE_READ: u32 = 1;
const SHARE_ALL: u32 = 7;

fn opened(path: &Path, share: u32) -> File {
    let mut options = OpenOptions::new();
    options.read(true).share_mode(share);
    options.open(path).expect("it opens")
}

#[test]
fn the_sweep_leaves_another_processs_file() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    let other = process::id().wrapping_add(1);
    let path = folder.join(names::temporary_file("token", other, 1));
    fs::write(&path, NEW).expect("written");
    // As a put opens it: shared with nobody.
    let open = opened(&path, 0);
    assert_eq!(files(&base).kind("token"), Ok(None));
    assert!(path.exists(), "it is being written");
    let mut clearing = files(&base);
    clearing.on_step(|_| Ok(()));
    assert_eq!(clearing.clear(), Err(ErrorCode::Io), "a clear says so");
    assert!(path.exists());
    assert_eq!(clearing.delete("token"), Ok(false), "a delete too");
    assert!(path.exists(), "the put goes on");
    drop(open);
    assert_eq!(clearing.delete("token"), Ok(false));
    assert!(!path.exists(), "nobody holds it");
}

#[test]
fn nobody_takes_a_puts_file_away() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    let mut files = files(&base);
    files.on_step(move |step| {
        // From its making to its rename.
        let is_there = [Step::Created, Step::Written, Step::Synced, Step::Rename];
        if is_there.contains(&step) {
            let names = names_in(&folder);
            let path = folder.join(&names[0]);
            let code = |taken: io::Result<()>| taken.err().and_then(|error| error.raw_os_error());
            let violation = Some(32);
            assert_eq!(code(fs::remove_file(&path)), violation, "{step:?}");
            assert_eq!(code(own_file::remove_left(&path)), violation, "{step:?}");
            assert_eq!(code(File::open(&path).map(drop)), violation, "{step:?}");
        }
        Ok(())
    });
    assert_eq!(files.replace("token", NEW), Ok(()), "one write was enough");
    assert_eq!(read(&files, "token"), found(NEW));
}

/// Another program holds the secret's file with `share` until the `lets_go`th try of `step`.
fn hold(files: &mut BlobFiles, path: PathBuf, share: u32, step: Step, lets_go: usize) {
    let holder = Mutex::new(Some(opened(&path, share)));
    let tries = AtomicUsize::new(0);
    files.on_step(move |at| {
        if at == step && tries.fetch_add(1, Ordering::SeqCst) == lets_go {
            holder.lock().expect("no panic").take();
        }
        Ok(())
    });
}

#[test]
fn a_scanner_that_lets_go_stops_no_put() {
    for (share, step) in [(0, Step::Open), (SHARE_READ, Step::Rename)] {
        let base = TemporaryFolder::new();
        files(&base).replace("token", OLD).expect("a put");
        let mut held = files(&base);
        hold(&mut held, made(&base).join("s-token.blob"), share, step, 3);
        assert_eq!(held.replace("token", NEW), Ok(()), "{step:?}");
        assert_eq!(read(&files(&base), "token"), found(NEW));
    }
}

#[test]
fn a_scanner_that_stays_keeps_the_old_file() {
    let base = TemporaryFolder::new();
    files(&base).replace("token", OLD).expect("a put");
    let path = made(&base).join("s-token.blob");
    let holder = opened(&path, SHARE_READ);
    let mut held = files(&base);
    held.on_step(|_| Ok(()));
    assert_eq!(held.replace("token", NEW), Err(ErrorCode::Io));
    assert_eq!(held.delete("token"), Err(ErrorCode::Io));
    assert_eq!(held.clear(), Err(ErrorCode::Io));
    assert_eq!(read(&held, "token"), found(OLD), "it can still be read");
    drop(holder);
    let alone = opened(&path, 0);
    assert_eq!(read(&held, "token"), Err(ErrorCode::Io), "never none");
    assert_eq!(held.kind("token"), Err(ErrorCode::Io), "never none");
    drop(alone);
    assert_eq!(read(&held, "token"), found(OLD));
    assert_eq!(names_in(&made(&base)), ["s-token.blob"]);
}

#[test]
fn a_file_found_in_another_case_is_ours() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    fs::write(folder.join("S-TOKEN.BLOB"), OLD).expect("written");
    let files = files(&base);
    assert_eq!(read(&files, "token"), found(OLD));
    assert_eq!(files.count(), Ok(1));
    assert_eq!(files.clear(), Ok(()));
    assert_eq!(names_in(&folder).len(), 0);
}

#[test]
fn a_file_marked_read_only_goes_too() {
    let base = TemporaryFolder::new();
    let files = files(&base);
    files.replace("token", OLD).expect("a put");
    let path = made(&base).join("s-token.blob");
    let mut permissions = fs::metadata(&path).expect("there").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).expect("set");
    let done = files.replace("token", NEW);
    note(&format!("a put over a file marked read only: {done:?}"));
    let left = if done.is_ok() { NEW } else { OLD };
    assert_eq!(read(&files, "token"), found(left));
    assert_eq!(files.delete("token"), Ok(true));
}

#[test]
fn a_file_open_elsewhere_is_replaced_if_shared() {
    let base = TemporaryFolder::new();
    files(&base).replace("token", OLD).expect("a put");
    let path = made(&base).join("s-token.blob");
    let mut holder = opened(&path, SHARE_ALL);
    let mut held = files(&base);
    held.on_step(|_| Ok(()));
    assert_eq!(held.replace("token", NEW), Ok(()), "it shares the delete");
    assert_eq!(read(&held, "token"), found(NEW));
    let mut old = Vec::new();
    holder.read_to_end(&mut old).expect("the handle is good");
    assert_eq!(old, OLD, "the holder reads what it opened");
    drop(holder);
    assert_eq!(names_in(&made(&base)), ["s-token.blob"]);

    for share in [0, SHARE_READ, 3] {
        let holder = opened(&path, share);
        let own = made(&base).join("s-token.1-1.tmp");
        let mut own = OwnFile::create(own).expect("made");
        let code = own
            .rename(&path)
            .err()
            .and_then(|error| error.raw_os_error());
        note(&format!(
            "a rename over a file held with sharing {share}: {code:?}"
        ));
        assert!(code.is_some_and(|code| HELD.contains(&code)), "{code:?}");
        drop(own);
        drop(holder);
        assert_eq!(names_in(&made(&base)), ["s-token.blob"], "nothing is left");
        assert_eq!(read(&held, "token"), found(NEW));
    }
}

#[test]
fn a_long_folder_is_no_hindrance() {
    let base = TemporaryFolder::new();
    let deep = base.join("d".repeat(120)).join("e".repeat(120));
    fs::create_dir_all(&deep).expect("made");
    let files = files(&deep);
    assert_eq!(files.replace("token", OLD), Ok(()));
    assert_eq!(files.replace("token", NEW), Ok(()));
    assert_eq!(read(&files, "token"), found(NEW));
}

/// How long the test below looks for the fault.
const LOOKS_FOR_THE_FAULT: Duration = Duration::from_secs(60);

/// What a put did before its file was renamed by its handle: closed, renamed and swept by name. It
/// notes how often a stored file was gone, and holds nothing: a machine may never show it.
#[test]
#[ignore = "a measurement of a minute: how often a sweep by name takes a stored file"]
fn a_sweep_by_name_can_take_a_file() {
    let base = TemporaryFolder::new();
    let folder = made(&base);
    let is_over = AtomicBool::new(false);
    let (mut puts, mut lost) = (0_u32, 0_u32);
    thread::scope(|scope| {
        scope.spawn(|| {
            while !is_over.load(Ordering::SeqCst) {
                for entry in fs::read_dir(&folder).expect("a folder").flatten() {
                    if names::temporary_of(&entry.file_name()).is_some() {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
        });
        let begun = std::time::Instant::now();
        let path = folder.join("s-token.blob");
        while begun.elapsed() < LOOKS_FOR_THE_FAULT {
            puts += 1;
            let temporary = folder.join(names::temporary_file("token", 1, puts.into()));
            let is_stored =
                fs::write(&temporary, NEW).is_ok() && fs::rename(&temporary, &path).is_ok();
            let is_gone =
                fs::symlink_metadata(&path).is_err_and(|error| error.kind() == ErrorKind::NotFound);
            lost += u32::from(is_stored && is_gone);
        }
        is_over.store(true, Ordering::SeqCst);
    });
    note(&format!(
        "the old way by name: puts={puts}, stored and gone={lost}"
    ));
}
