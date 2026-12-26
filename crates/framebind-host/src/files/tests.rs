use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;

use super::*;
use crate::testing::WAIT;

/// A folder of its own under the system's temporary folder, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir =
            std::env::temp_dir().join(format!("framebind-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch folder");
        Scratch(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read(path: &Path, max_bytes: usize) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    let path = FilePath::new(path.to_str().expect("a UTF-8 path")).expect("a valid path");
    HostFiles::new().read(&path, max_bytes, &CancelToken::new())
}

fn write_file(path: &Path, bytes: &[u8]) {
    let mut file = File::create(path).expect("created");
    file.write_all(bytes).expect("written");
}

/// Both ways of reading a size, on the open file at `path`: `fstat` (Android, Linux, the
/// native Mac) and the seek (iOS targets).
fn both_sizes(path: &Path) -> [Result<u64, ImageError>; 2] {
    let mut file = open_without_waiting(path).expect("opened");
    let by_metadata = size_by_metadata(&file, &NO_KERNEL_DEVICES);
    let by_seek = size_by_seek(&mut file);
    [by_metadata, by_seek]
}

#[test]
fn a_regular_file_is_read_whole() {
    let scratch = Scratch::new("regular");
    let path = scratch.path("picture");
    write_file(&path, b"encoded picture");
    let bytes = read(&path, 1024).expect("read");
    assert_eq!(bytes.as_slice(), b"encoded picture");
    assert_eq!(both_sizes(&path), [Ok(15), Ok(15)]);
}

#[test]
fn a_missing_file_is_not_found() {
    let scratch = Scratch::new("missing");
    assert_eq!(read(&scratch.path("none"), 1024), Err(ImageError::NotFound));
}

/// A FIFO with no writer: the open does not wait for one, and the reader refuses it at once,
/// on either way of reading the size.
#[test]
fn the_file_reader_refuses_a_fifo_without_blocking() {
    let scratch = Scratch::new("fifo");
    let path = scratch.path("pipe");
    let made = Command::new("mkfifo")
        .arg(&path)
        .status()
        .expect("mkfifo runs");
    assert!(made.success(), "mkfifo made the pipe");
    let (tx, rx) = mpsc::channel();
    let fifo = path.clone();
    std::thread::spawn(move || {
        let _ = tx.send((read(&fifo, 1024), both_sizes(&fifo)));
    });
    // A hang guard: an open or a read that waits for a writer never answers.
    let (result, sizes) = rx.recv_timeout(WAIT).expect("the reader did not block");
    assert_eq!(result, Err(ImageError::Io));
    assert_eq!(sizes, [Err(ImageError::Io), Err(ImageError::Io)]);
}

/// Character devices: not regular to `fstat`, and a size of 0 to the seek.
#[test]
fn the_file_reader_refuses_a_device() {
    for device in ["/dev/null", "/dev/zero"] {
        let path = Path::new(device);
        assert_eq!(read(path, 1024), Err(ImageError::Io), "{device}");
        let [by_metadata, by_seek] = both_sizes(path);
        assert_eq!(by_metadata, Err(ImageError::Io), "{device} to fstat");
        assert_eq!(by_seek, Ok(0), "{device} to the seek: refused as empty");
    }
}

/// Paths under `/proc/` and `/sys/` are refused before the open: `Io`, never `NotFound`, also
/// where neither folder exists (a Mac).
#[test]
fn the_file_reader_refuses_proc() {
    for path in [
        "/proc",
        "/proc/self/status",
        "/proc/self/mem",
        "//proc/./self/maps",
        "/sys",
        "/sys/kernel/notes",
    ] {
        assert_eq!(read(Path::new(path), 1024), Err(ImageError::Io), "{path}");
    }
    // The path check alone, as written, on every host: where `/proc` exists its files are also
    // refused by their size, so only these asserts fail when the check goes.
    for path in [
        "/proc",
        "/proc/self/status",
        "//proc/./self/maps",
        "/sys",
        "/sys/kernel/notes",
        "/data/../proc/self/maps",
        "/x/../sys/kernel/notes",
        "/data/user/0/app/../files/photo.jpg",
    ] {
        assert!(refused_path(Path::new(path)), "{path}");
    }
    for path in [
        "/procfs/x",
        "/data/proc/x",
        "/data/sys/photo.jpg",
        "/data/.../x",
    ] {
        assert!(!refused_path(Path::new(path)), "{path}");
    }
}

/// A path with a `..` component is refused before the open, wherever it leads: `..` could climb
/// into `/proc` or `/sys` past the path check.
#[test]
fn a_parent_component_is_refused() {
    let scratch = Scratch::new("parent");
    std::fs::create_dir_all(scratch.path("sub")).expect("a sub-folder");
    write_file(&scratch.path("picture"), b"encoded picture");
    assert!(
        read(&scratch.path("picture"), 1024).is_ok(),
        "the plain path reads"
    );
    let climbing = scratch.0.join("sub").join("..").join("picture");
    assert_eq!(read(&climbing, 1024), Err(ImageError::Io));
}

/// The device of `path`, as `fstat` reports it.
#[cfg(not(target_os = "ios"))]
fn device_of(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).expect("metadata").dev()
}

/// A file on the device of `/proc` or `/sys` is refused after the open, so a symbolic link into
/// either folder is: here a scratch folder's device stands in for `/proc`'s, as a Mac has none.
#[cfg(not(target_os = "ios"))]
#[test]
fn a_file_on_a_kernel_device_is_refused() {
    let scratch = Scratch::new("kernel-device");
    let target = scratch.path("status");
    write_file(&target, b"kernel numbers");
    let link = scratch.path("link");
    std::os::unix::fs::symlink(&target, &link).expect("a symbolic link");
    let file_path = |path: &Path| FilePath::new(path.to_str().expect("UTF-8")).expect("valid");
    let cancel = CancelToken::new();
    for kernel in [
        [Some(device_of(&scratch.0)), None],
        [None, Some(device_of(&scratch.0))],
    ] {
        let reader = HostFiles::with_kernel_devices(kernel);
        for path in [&target, &link] {
            assert_eq!(
                reader.read(&file_path(path), 1024, &cancel),
                Err(ImageError::Io),
                "{kernel:?}"
            );
        }
    }
    assert!(
        HostFiles::new()
            .read(&file_path(&link), 1024, &cancel)
            .is_ok(),
        "the same link reads where its device is no kernel folder's"
    );
}

/// Where `/proc` or `/sys` exists (Linux, Android), a symbolic link to one of their files is
/// refused. On a Mac neither exists and the seam test above stands in.
#[cfg(not(target_os = "ios"))]
#[test]
fn a_link_into_proc_or_sys_is_refused() {
    let scratch = Scratch::new("kernel-link");
    for (n, target) in ["/proc/self/status", "/sys/kernel/notes", "/sys/power/state"]
        .iter()
        .enumerate()
    {
        let target = Path::new(target);
        if !target.exists() {
            continue;
        }
        let link = scratch.path(&format!("link{n}"));
        std::os::unix::fs::symlink(target, &link).expect("a symbolic link");
        assert_eq!(
            read(&link, 1 << 20),
            Err(ImageError::Io),
            "{}",
            target.display()
        );
    }
}

#[test]
fn an_empty_file_is_refused() {
    let scratch = Scratch::new("empty");
    let path = scratch.path("empty");
    write_file(&path, b"");
    assert_eq!(read(&path, 1024), Err(ImageError::Io));
}

#[test]
fn a_folder_is_refused() {
    let scratch = Scratch::new("folder");
    assert_eq!(read(&scratch.0, 1024), Err(ImageError::Io));
    assert_eq!(
        size_by_metadata(&File::open(&scratch.0).expect("opened"), &NO_KERNEL_DEVICES),
        Err(ImageError::Io)
    );
}

/// A sparse file of 8 GiB: refused from its size before a byte is read or a buffer made.
#[test]
fn a_file_past_the_cap_is_never_read_whole() {
    let scratch = Scratch::new("large");
    let path = scratch.path("large");
    File::create(&path)
        .expect("created")
        .set_len(8 << 30)
        .expect("a sparse length");
    let heap = crate::testing::heap::ops_here(|| {
        assert_eq!(read(&path, 32 << 20), Err(ImageError::TooLarge));
    });
    assert!(heap < 16, "no buffer for the file: {heap} heap operations");
    write_file(&path, &[1; 33]);
    assert_eq!(
        read(&path, 32),
        Err(ImageError::TooLarge),
        "one byte past the cap"
    );
    assert_eq!(read(&path, 33).map(|b| b.len()), Ok(33), "at the cap");
}

#[test]
fn a_cancelled_read_reads_nothing() {
    let scratch = Scratch::new("cancelled");
    let path = scratch.path("picture");
    write_file(&path, b"encoded picture");
    let cancel = CancelToken::new();
    cancel.cancel();
    let file_path = FilePath::new(path.to_str().expect("UTF-8")).expect("valid");
    assert_eq!(
        HostFiles::new().read(&file_path, 1024, &cancel),
        Err(ImageError::Cancelled)
    );
    let mut source: &[u8] = b"abc";
    assert_eq!(
        read_exactly(&mut source, 3, 3, &cancel),
        Err(ImageError::Cancelled)
    );
}

/// A file whose bytes are more or fewer than the size read before: refused, `TooLarge` when it
/// grew past the cap.
#[test]
fn a_file_that_changed_size_is_refused() {
    let cancel = CancelToken::new();
    let mut grew: &[u8] = b"abcd";
    assert_eq!(
        read_exactly(&mut grew, 3, 3, &cancel),
        Err(ImageError::TooLarge)
    );
    let mut grew_within: &[u8] = b"abcd";
    assert_eq!(
        read_exactly(&mut grew_within, 3, 10, &cancel),
        Err(ImageError::Io)
    );
    let mut shrank: &[u8] = b"ab";
    assert_eq!(
        read_exactly(&mut shrank, 3, 10, &cancel),
        Err(ImageError::Io)
    );
    let mut exact: &[u8] = b"abc";
    assert_eq!(
        read_exactly(&mut exact, 3, 3, &cancel).map(|b| b.to_vec()),
        Ok(b"abc".to_vec())
    );
}
