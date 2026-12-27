use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const _: () = {
    const fn send_sync<T: Send + Sync>() {}
    send_sync::<MappedFile>();
};

/// A fresh directory under the system's temporary directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "framebind-android-mapped-file-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        TempDir(dir)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).expect("temp file");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// [`MappedFile::open_in`] on a test's own file, at most 1 MiB.
fn open_in(path: &Path, folders: &[&str]) -> Option<MappedFile> {
    // SAFETY: only the test that made the file has it, and none writes it while it is mapped.
    unsafe { MappedFile::open_in(path, 1 << 20, folders) }
}

/// [`MappedFile::open_root_owned_in`], at most 1 MiB.
#[cfg(not(target_os = "ios"))]
fn open_root_owned_in(path: &Path, folders: &[&str]) -> Option<MappedFile> {
    // SAFETY: a test's own file, as above, or `/etc/passwd`, which the system's tools replace by a
    // rename.
    unsafe { MappedFile::open_root_owned_in(path, 1 << 20, folders) }
}

/// A few pages and an odd tail, every byte different from its neighbours.
fn sample() -> Vec<u8> {
    (0..3 * 16384 + 1234)
        .map(|i: u32| (i * 7 % 251) as u8)
        .collect()
}

#[test]
fn mapped_bytes_are_the_files_bytes() {
    let dir = TempDir::new();
    let bytes = sample();
    let path = dir.file("font.ttf", &bytes);
    let mapped = map_file(&path, 1 << 20).expect("mapped");
    assert_eq!(mapped.as_ref(), bytes.as_slice());
    // Exactly at the cap is allowed.
    assert!(map_file(&path, bytes.len() as u64).is_some());
}

#[test]
fn only_non_empty_regular_files_within_the_cap_are_mapped() {
    let dir = TempDir::new();
    let empty = dir.file("empty.ttf", &[]);
    let big = dir.file("big.ttf", &sample());
    assert!(map_file(&empty, 1 << 20).is_none(), "empty");
    assert!(map_file(&dir.0, 1 << 20).is_none(), "directory");
    assert!(
        map_file(&dir.0.join("missing.ttf"), 1 << 20).is_none(),
        "missing"
    );
    assert!(
        map_file(&big, sample().len() as u64 - 1).is_none(),
        "over the cap"
    );
    assert!(
        map_file(Path::new("/dev/null"), 1 << 20).is_none(),
        "device"
    );
}

#[test]
fn the_mapping_outlives_the_file_handle_and_the_name() {
    let dir = TempDir::new();
    let bytes = sample();
    let path = dir.file("font.ttf", &bytes);
    // `map_file` closes its handle before returning; unlinking the name leaves the pages.
    let mapped = map_file(&path, 1 << 20).expect("mapped");
    std::fs::remove_file(&path).expect("unlink");
    assert_eq!(mapped.as_ref(), bytes.as_slice());
    // Usable from another thread, and unmapped there.
    let len = std::thread::spawn(move || mapped.as_ref().len())
        .join()
        .expect("thread");
    assert_eq!(len, bytes.len());
}

#[test]
fn only_read_only_system_locations_count() {
    for path in [
        "/system/fonts/Roboto-Regular.ttf",
        "/system_ext/fonts/x.ttf",
        "/product/fonts/x.ttf",
        "/vendor/fonts/x.ttf",
    ] {
        assert!(under_system_dirs(Path::new(path)), "{path}");
    }
    for path in [
        "/data/fonts/files/x.ttf",
        "/data/local/tmp/x.ttf",
        "/systemx/fonts/x.ttf",
        "/apex/com.android.example/fonts/x.ttf",
        "/system",
        "/",
        "system/fonts/x.ttf",
        "/system/../data/x",
        "/system/fonts/../../data/x",
    ] {
        assert!(!under_system_dirs(Path::new(path)), "{path}");
    }
    // Resolved first: a relative path, a missing one and one whose `..` leaves the system
    // partition are not system paths.
    for path in ["fonts/x.ttf", "/system/../data/x", "/data/local/tmp/x.ttf"] {
        assert!(system_path(Path::new(path)).is_none(), "{path}");
    }
    // A temporary file is not a system font, so `open` does not map it.
    let dir = TempDir::new();
    let path = dir.file("font.ttf", &sample());
    assert!(system_path(&path).is_none());
    assert!(MappedFile::open(&path, 1 << 20).is_none());
}

#[test]
fn links_are_judged_and_mapped_by_their_target() {
    // A link to a temporary file is not a system path, and maps the file it names.
    let dir = TempDir::new();
    let target = dir.file("font.ttf", &sample());
    let link = dir.0.join("link.ttf");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");
    assert!(system_path(&link).is_none());
    assert!(map_file(&link, 1 << 20).is_some(), "map_file follows links");
}

#[test]
fn a_file_len_matches_its_bytes() {
    let dir = TempDir::new();
    let bytes = sample();
    let path = dir.file("font.ttf", &bytes);
    let file = File::open(&path).expect("open");
    let expected = Some(bytes.len() as u64);
    assert_eq!(file_len(&file), expected, "the target's own way");
    assert_eq!(file_len_by_seek(&file), expected, "by lseek");
    let empty = File::open(dir.file("empty.ttf", &[])).expect("open");
    assert_eq!(file_len_by_seek(&empty), Some(0), "empty by lseek");
}

#[test]
fn open_in_takes_the_folders_it_is_given() {
    // A mapped copy of a temporary file is refused by the Android list and taken by a list that
    // names its folder (resolved: the temporary folder can itself sit behind a link).
    let dir = TempDir::new();
    let path = dir.file("font.ttf", &sample());
    let real = std::fs::canonicalize(&dir.0).expect("canonical");
    let folder = real.to_str().expect("utf-8 temp folder");
    assert!(MappedFile::open(&path, 1 << 20).is_none(), "android list");
    assert!(open_in(&path, &[folder]).is_some(), "own list");
    assert!(open_in(&path, &["/nowhere"]).is_none(), "other list");
    assert!(open_in(&path, &[]).is_none(), "no folders");
}

#[test]
fn a_folder_prefix_needs_normal_components_below_it() {
    let folders = ["/System/Library/Fonts"];
    for (case, path) in [
        ("file", "/System/Library/Fonts/SFNS.ttf"),
        ("nested", "/System/Library/Fonts/Sub/x.ttf"),
    ] {
        assert!(under_folders(Path::new(path), &folders), "{case}");
    }
    for (case, path) in [
        ("dot dot below", "/System/Library/Fonts/../../etc/hosts"),
        ("dot dot inside", "/System/Library/../Library/Fonts/x.ttf"),
        ("relative", "System/Library/Fonts/x.ttf"),
        ("the folder", "/System/Library/Fonts"),
        ("sibling name", "/System/Library/FontsX/x.ttf"),
        ("parent", "/System/Library"),
        ("other folder", "/Library/Fonts/x.ttf"),
    ] {
        assert!(!under_folders(Path::new(path), &folders), "{case}");
    }
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "absolute path and not the root")]
fn a_relative_folder_is_a_bug() {
    under_folders(Path::new("/system/fonts/x.ttf"), &["system"]);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "absolute path and not the root")]
fn the_root_is_not_a_folder() {
    under_folders(Path::new("/etc/hosts"), &["/"]);
}

#[test]
#[cfg(not(target_os = "ios"))]
fn only_roots_unshared_files_pass_the_check() {
    for (case, uid, mode, passes) in [
        ("root 644", 0, 0o100_644, true),
        ("root 444", 0, 0o100_444, true),
        ("root 755", 0, 0o100_755, true),
        ("another owner", 1000, 0o100_644, false),
        ("the overflow owner", 65534, 0o100_644, false),
        ("group writes", 0, 0o100_664, false),
        ("others write", 0, 0o100_646, false),
    ] {
        assert_eq!(only_root_writes(uid, mode), passes, "{case}");
    }
}

#[test]
#[cfg(not(target_os = "ios"))]
fn a_file_others_can_write_is_not_mapped() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new();
    let path = dir.file("font.ttf", &sample());
    // Everyone may write it, so it is refused when the tests run as root too.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).expect("chmod");
    let real = std::fs::canonicalize(&dir.0).expect("canonical");
    let folder = real.to_str().expect("utf-8 temp folder");
    assert!(open_in(&path, &[folder]).is_some());
    assert!(open_root_owned_in(&path, &[folder]).is_none());
}

#[test]
#[cfg(not(target_os = "ios"))]
fn a_root_owned_file_is_mapped() {
    // A root-owned 644 file every Unix has; `/etc` is itself a link on a Mac.
    let path = std::fs::canonicalize("/etc/passwd").expect("a Unix has one");
    let folder = path.parent().and_then(Path::to_str).expect("its folder");
    let bytes = std::fs::read(&path).expect("readable");
    let mapped = open_root_owned_in(&path, &[folder]).expect("mapped");
    assert_eq!(mapped.as_ref(), bytes.as_slice());
    assert!(
        open_root_owned_in(&path, &["/nowhere"]).is_none(),
        "the folders count too"
    );
}

/// A hang guard for an open that must not wait.
#[cfg(not(target_os = "ios"))]
const WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// What `open` answers for `pipe`, a pipe nobody writes to, or `None` when it still waits after
/// [`WAIT`]. Then the pipe gets a writer, so the waiting thread ends.
#[cfg(not(target_os = "ios"))]
fn opened_in_time(pipe: &Path, open: impl FnOnce(&Path) -> bool + Send + 'static) -> Option<bool> {
    let (answer, answers) = std::sync::mpsc::channel();
    let path = pipe.to_path_buf();
    let opener = std::thread::spawn(move || answer.send(open(&path)));
    let opened = answers.recv_timeout(WAIT).ok();
    if opened.is_none() {
        // Opened for both, which never waits for another end of the pipe.
        let both = File::options().read(true).write(true).open(pipe);
        let _ = opener.join();
        drop(both);
    }
    opened
}

#[test]
#[cfg(not(target_os = "ios"))]
fn opening_a_pipe_never_waits() {
    let dir = TempDir::new();
    let real = std::fs::canonicalize(&dir.0).expect("canonical");
    let pipe = real.join("font.ttf");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.expect("mkfifo runs").success());
    let folder = real.to_str().expect("utf-8 temp folder").to_owned();
    let root_folder = folder.clone();
    let read = opened_in_time(&pipe, |path| {
        super::super::read_font(path, 1 << 20).is_some()
    });
    let mapped = opened_in_time(&pipe, move |path| open_in(path, &[&folder]).is_some());
    let roots = opened_in_time(&pipe, move |path| {
        open_root_owned_in(path, &[&root_folder]).is_some()
    });
    // `None`: the open waited for a writer. A pipe is no font either way.
    assert_eq!([read, mapped, roots], [Some(false); 3]);
}

#[test]
#[cfg(not(target_os = "ios"))]
fn a_root_owned_files_link_is_refused() {
    // A link put at the resolved path after it was resolved, to a file that passes the check.
    let target = std::fs::canonicalize("/etc/passwd").expect("a Unix has one");
    let dir = TempDir::new();
    let link = dir.0.join("font.ttf");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");
    assert!(map_root_owned(&target, 1 << 20).is_some(), "the file");
    assert!(map_root_owned(&link, 1 << 20).is_none(), "a link to it");
}
