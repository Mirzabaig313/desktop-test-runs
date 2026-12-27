//! The folder and the file on a real disk: what is refused, what a save leaves behind, and who can
//! read it. A process that ends inside a save is in `settings/tests/processes.rs`.

use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};

use super::*;
use crate::format::Value;
use crate::test_support::{EMPTY_FILE, ON_FILE, TemporaryFolder, names_in};

fn file_in(folder: &Path) -> SettingsFile {
    SettingsFile::new(folder, "app").expect("a good name")
}

/// Whether the file holds `on = true` and nothing else.
fn reads_on(file: &SettingsFile) -> bool {
    let read = file.read().ok();
    read.is_some_and(|read| read.len() == 1 && read.get("on") == Some(&Value::Bool(true)))
}

/// A name of a temporary file that no process uses: no process has the number 0.
fn old_temporary(count: u32) -> String {
    format!("app.settings.0-00000000000000ff-{count}.tmp")
}

/// Takes the temporary files away, as an open of another process does.
fn take_temporaries(folder: &Path) {
    for name in names_in(folder)
        .iter()
        .filter(|name| name.ends_with(".tmp"))
    {
        fs::remove_file(folder.join(name)).expect("it is there");
    }
}

#[test]
fn a_missing_file_opens_empty() {
    let folder = TemporaryFolder::new();
    let missing = folder.join("not-made");
    let file = file_in(&missing);
    assert_eq!(file.check(), Ok(()));
    assert_eq!(file.read().map(|read| read.len()), Ok(0));
    assert!(!missing.exists(), "an open makes no folder");
    let file = file_in(&folder);
    assert_eq!(file.check(), Ok(()));
    assert_eq!(file.read().map(|read| read.len()), Ok(0));
    assert!(names_in(&folder).is_empty(), "an open makes no file");
}

#[test]
fn a_file_past_the_cap_is_refused() {
    let folder = TemporaryFolder::new();
    let path = folder.join("app.settings");
    // On Unix a sparse file of 1 TiB, which no test reads whole.
    let len = if cfg!(unix) { 1 << 40 } else { 65_537 };
    let large = File::create(&path).expect("a file");
    large.set_len(len).expect("a large file");
    let read = file_in(&folder).read().map(|read| read.len());
    assert_eq!(read, Err(SettingsError::Corrupt));
    // A later version may hold more: its size is no damage.
    let mut later = File::create(&path).expect("a file");
    later.write_all(b"FBS\x02").expect("a start");
    later.set_len(len).expect("a large file");
    let read = file_in(&folder).read().map(|read| read.len());
    assert_eq!(read, Err(SettingsError::UnknownVersion));
}

#[test]
fn a_name_for_no_file_is_refused() {
    let long = "a".repeat(65);
    let bad = [
        "", ".", "..", "../app", "a/b", "a\\b", "App", ".app", "a:b", &long, "con", "nul", "com1",
        "lpt9", "nul.app",
    ];
    for name in bad {
        let file = SettingsFile::new(Path::new("folder"), name);
        assert_eq!(file.err(), Some(SettingsError::BadName), "{name:?}");
    }
    for name in [
        "a",
        "app-1.dev_2",
        "console",
        "com10",
        "com",
        "comx",
        "app.nul",
    ] {
        assert!(
            SettingsFile::new(Path::new("folder"), name).is_ok(),
            "{name}"
        );
    }
}

#[test]
fn a_save_replaces_the_file_whole() {
    let folder = TemporaryFolder::new();
    let file = file_in(&folder);
    assert_eq!(file.replace(&[1; 5_000]), Ok(()));
    assert_eq!(file.replace(ON_FILE), Ok(()));
    assert_eq!(fs::read(file.path()).expect("the file"), ON_FILE);
    assert_eq!(names_in(&folder), ["app.settings"]);
}

#[test]
fn a_leftover_temp_file_is_ignored() {
    let folder = TemporaryFolder::new();
    let file = file_in(&folder);
    file.replace(ON_FILE).expect("a save");
    fs::write(folder.join(old_temporary(1)), b"half a sa").expect("a leftover");
    assert!(reads_on(&file));
}

#[test]
fn a_save_works_after_a_killed_save() {
    let folder = TemporaryFolder::new();
    let file = file_in(&folder);
    // What a save leaves that ends before its rename.
    let (temporary, _) = file.create_temporary().expect("a temporary file");
    std::mem::forget(temporary);
    // Something lies at the names this process takes next.
    let next = NEXT_TEMPORARY.load(Ordering::Relaxed);
    let leftovers = next..next + MAX_TEMPORARY_NAMES as u64 / 2;
    for count in leftovers {
        let name = file.temporary_name(count);
        fs::write(folder.join(name), b"left").expect("a leftover");
    }
    assert_eq!(file.replace(EMPTY_FILE), Ok(()));
    assert_eq!(file.replace(ON_FILE), Ok(()));
    assert!(reads_on(&file));
}

#[test]
fn old_temporary_files_are_removed_at_open() {
    let folder = TemporaryFolder::new();
    let file = file_in(&folder);
    let kept = [
        "app.settings",
        "app.settings.1-00000000000000ff-2.tmp.old",
        "app.settings.1-00000000000000ff.tmp",
        "app.settings.1-00000000000000ff-.tmp",
        "app.settings.1-00000000000000fF-2.tmp",
        "app.settings.1-0000000000000ff-2.tmp",
        "app.settings.1-00000000000000ff-2-3.tmp",
        "app.settings.x-00000000000000ff-2.tmp",
        "app.settings.tmp",
        "other.settings.0-00000000000000ff-1.tmp",
    ];
    for name in kept {
        fs::write(folder.join(name), ON_FILE).expect("a file");
    }
    fs::write(folder.join(old_temporary(1)), b"left").expect("a leftover");
    fs::write(folder.join(old_temporary(2)), b"").expect("a leftover");
    // Another sandbox can have this process's id.
    let same_id = format!("app.settings.{}-00000000000000ff-0.tmp", process::id());
    fs::write(folder.join(same_id), b"").expect("a leftover");
    file.remove_old_temporaries();
    let mut kept = kept.map(str::to_owned);
    kept.sort_unstable();
    assert_eq!(names_in(&folder), kept);
}

#[test]
fn a_temporary_file_taken_away_is_written_again() {
    let folder = TemporaryFolder::new();
    let file = file_in(&folder);
    let other = folder.to_path_buf();
    let writes = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&writes);
    file.on_step(move |step| {
        // Another process opens the settings just before the first rename.
        if step == Step::Synced && count.fetch_add(1, Ordering::Relaxed) == 0 {
            take_temporaries(&other);
        }
        Ok(())
    });
    assert_eq!(file.replace(ON_FILE), Ok(()));
    assert_eq!(writes.load(Ordering::Relaxed), 2);
    assert!(reads_on(&file));
}

#[test]
fn a_save_gives_up_after_its_tries() {
    let folder = TemporaryFolder::new();
    let file = file_in(&folder);
    let other = folder.to_path_buf();
    let writes = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&writes);
    file.on_step(move |step| {
        if step == Step::Synced {
            count.fetch_add(1, Ordering::Relaxed);
            take_temporaries(&other);
        }
        Ok(())
    });
    assert_eq!(file.replace(ON_FILE), Err(SettingsError::Io));
    assert_eq!(writes.load(Ordering::Relaxed), MAX_RENAME_TRIES);
}

#[test]
fn a_failed_save_keeps_the_old_file() {
    let folder = TemporaryFolder::new();
    let file = file_in(&folder);
    file.replace(ON_FILE).expect("a save");
    for failing in [
        Step::Created,
        Step::Written,
        Step::SyncAnswered,
        Step::Synced,
    ] {
        file.on_step(move |step| {
            if step == failing {
                return Err(io::Error::from(ErrorKind::StorageFull));
            }
            Ok(())
        });
        assert_eq!(file.replace(EMPTY_FILE), Err(SettingsError::Io));
        assert!(reads_on(&file), "{failing:?}");
        assert_eq!(names_in(&folder), ["app.settings"], "{failing:?}");
    }
}

#[test]
fn the_file_is_synced_before_its_rename() {
    let folder = TemporaryFolder::new();
    let file = file_in(&folder);
    let steps = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&steps);
    file.on_step(move |step| {
        seen.lock().expect("no panic").push(step);
        Ok(())
    });
    file.replace(ON_FILE).expect("a save");
    let steps = steps.lock().expect("no panic").clone();
    let order = [
        Step::Created,
        Step::Written,
        Step::SyncAnswered,
        Step::Synced,
        Step::Renamed,
    ];
    assert_eq!(steps, order);
}

#[test]
fn a_sweep_leaves_this_process_its_files() {
    let folder = TemporaryFolder::new();
    let file = file_in(&folder);
    let other = file_in(&folder);
    let writes = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&writes);
    file.on_step(move |step| {
        if step == Step::Synced {
            count.fetch_add(1, Ordering::Relaxed);
            other.remove_old_temporaries();
        }
        Ok(())
    });
    assert_eq!(file.replace(ON_FILE), Ok(()));
    assert_eq!(writes.load(Ordering::Relaxed), 1);
}

#[test]
fn a_file_system_that_cannot_sync_saves() {
    let folder = TemporaryFolder::new();
    let file = file_in(&folder);
    for answer in [ErrorKind::Unsupported, ErrorKind::InvalidInput] {
        file.on_step(move |step| match step {
            Step::SyncAnswered => Err(answer.into()),
            _ => Ok(()),
        });
        assert_eq!(file.replace(ON_FILE), Ok(()), "{answer:?}");
        assert!(reads_on(&file));
    }
}

#[test]
fn what_is_no_file_is_corrupt() {
    let folder = TemporaryFolder::new();
    fs::create_dir(folder.join("app.settings")).expect("a folder");
    let file = file_in(&folder);
    let read = file.read().map(|read| read.len());
    assert_eq!(read, Err(SettingsError::Corrupt));
    assert_eq!(file.replace(ON_FILE), Err(SettingsError::Io));
    assert_eq!(names_in(&folder), ["app.settings"], "nothing is left over");
}

#[test]
fn a_folder_that_is_a_file_is_refused() {
    let folder = TemporaryFolder::new();
    let path = folder.join("folder");
    fs::write(&path, b"").expect("a file");
    assert_eq!(file_in(&path).check(), Err(SettingsError::FolderRefused));
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    use super::*;

    fn mode(path: &Path) -> u32 {
        let metadata = fs::symlink_metadata(path).expect("it is there");
        metadata.permissions().mode() & 0o777
    }

    #[test]
    fn a_new_file_is_for_the_owner_only() {
        let folder = TemporaryFolder::new();
        let made = folder.join("above").join("settings");
        let file = file_in(&made);
        let temporary_mode = Arc::new(Mutex::new(None));
        let (seen, inside) = (Arc::clone(&temporary_mode), made.clone());
        file.on_step(move |step| {
            if step == Step::Created {
                let temporary = inside.join(&names_in(&inside)[0]);
                *seen.lock().expect("no panic") = Some(mode(&temporary));
            }
            Ok(())
        });
        file.replace(ON_FILE).expect("a save");
        assert_eq!(*temporary_mode.lock().expect("no panic"), Some(0o600));
        assert_eq!(mode(&file.path()), 0o600);
        assert_eq!(mode(&made), 0o700);
        assert_eq!(mode(&folder.join("above")), 0o700);
    }

    #[test]
    fn a_link_in_place_of_the_temporary_file_is_not_followed() {
        let folder = TemporaryFolder::new();
        let target = folder.join("target");
        fs::write(&target, b"not ours").expect("a file");
        let file = file_in(&folder);
        let next = NEXT_TEMPORARY.load(Ordering::Relaxed);
        for count in next..next + MAX_TEMPORARY_NAMES as u64 / 2 {
            symlink(&target, folder.join(file.temporary_name(count))).expect("a link");
        }
        file.replace(ON_FILE).expect("a save");
        assert!(reads_on(&file));
        assert!(
            !fs::symlink_metadata(file.path())
                .expect("the file")
                .is_symlink()
        );
        take_temporaries(&folder);
        assert_eq!(names_in(&folder), ["app.settings", "target"]);
        assert_eq!(fs::read(&target).expect("the target"), b"not ours");
    }

    #[test]
    fn a_link_in_place_of_the_file_is_not_followed() {
        let folder = TemporaryFolder::new();
        let target = folder.join("target");
        fs::write(&target, ON_FILE).expect("a file");
        let file = file_in(&folder);
        symlink(&target, file.path()).expect("a link");
        let read = file.read().map(|read| read.len());
        assert_eq!(read, Err(SettingsError::Corrupt));
        file.replace(EMPTY_FILE).expect("a save");
        assert_eq!(fs::read(&target).expect("the target"), ON_FILE);
        assert_eq!(fs::read(file.path()).expect("the file"), EMPTY_FILE);
    }

    #[test]
    fn a_linked_folder_is_refused() {
        let folder = TemporaryFolder::new();
        let (real, link) = (folder.join("real"), folder.join("link"));
        fs::create_dir(&real).expect("a folder");
        symlink(&real, &link).expect("a link");
        // With a slash at the end the system would follow the link.
        for path in [link.clone(), link.join(""), link.join(".")] {
            let file = file_in(&path);
            assert_eq!(file.check(), Err(SettingsError::FolderRefused));
            assert_eq!(file.replace(ON_FILE), Err(SettingsError::FolderRefused));
        }
        assert!(names_in(&real).is_empty());
    }

    #[test]
    fn two_ways_to_a_file_are_one_path() {
        let folder = TemporaryFolder::new();
        let real = folder.join("real");
        fs::create_dir(&real).expect("a folder");
        symlink(&real, folder.join("link")).expect("a link");
        let straight = file_in(&real.join("settings"));
        let through_link = file_in(&folder.join("link").join("settings"));
        let before = straight.resolved_path();
        assert_eq!(through_link.resolved_path(), before);
        fs::create_dir(real.join("settings")).expect("a folder");
        assert_eq!(straight.resolved_path(), before, "a save made the folder");
        assert_eq!(through_link.resolved_path(), before);
        assert_ne!(file_in(&real).resolved_path(), before);
    }

    #[test]
    fn a_folder_of_another_user_is_refused() {
        let folder = TemporaryFolder::new();
        let metadata = fs::symlink_metadata(&*folder).expect("the folder");
        let own = reach::own_user_id().expect("a pipe");
        assert_eq!(own, metadata.uid(), "a pipe has the owner that files have");
        assert_eq!(reach::check_owner(&metadata, own), Ok(()));
        let other = own.wrapping_add(1);
        let refused = reach::check_owner(&metadata, other);
        assert_eq!(refused, Err(SettingsError::FolderRefused));
        // The root folder is root's; only a test that runs as root owns it.
        if own != 0 {
            let file = file_in(Path::new("/"));
            assert_eq!(file.check(), Err(SettingsError::FolderRefused));
            assert_eq!(file.replace(ON_FILE), Err(SettingsError::FolderRefused));
        }
    }
}
