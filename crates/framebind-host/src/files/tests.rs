//! The reader's behaviour on every system. What only one of them has is tested beside its half.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// A folder of its own under the system's temporary folder, removed when dropped.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new(name: &str) -> Scratch {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = format!("framebind-{name}-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(dir);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch folder");
        Scratch(dir)
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn read(path: &Path, max_bytes: usize) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    let path = FilePath::new(path.to_str().expect("a UTF-8 path")).expect("a valid path");
    HostFiles::new().read(&path, max_bytes, &CancelToken::new())
}

pub(crate) fn write_file(path: &Path, bytes: &[u8]) {
    let mut file = File::create(path).expect("created");
    file.write_all(bytes).expect("written");
}

/// Makes `link` a junction to `target`, which need not exist. A junction needs no right that a
/// test run may lack; a symbolic link does.
#[cfg(windows)]
pub(crate) fn make_junction(link: &Path, target: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([link, target])
        .output()
        .expect("cmd runs");
    assert!(made.status.success(), "mklink made the junction");
}

/// Three folder names that make a path below them longer than the 260 characters old Windows
/// calls take.
pub(crate) fn long_folders() -> String {
    ["a", "b", "c"].map(|name| name.repeat(100)).join("/")
}

#[test]
fn a_long_path_is_read() {
    let scratch = Scratch::new("long");
    let folder = scratch.path(&long_folders());
    std::fs::create_dir_all(&folder).expect("folders");
    let path = folder.join("picture");
    write_file(&path, b"encoded picture");
    assert_eq!(read(&path, 1024).map(|bytes| bytes.len()), Ok(15));
}

#[test]
fn a_regular_file_is_read_whole() {
    let scratch = Scratch::new("regular");
    let path = scratch.path("picture");
    write_file(&path, b"encoded picture");
    let bytes = read(&path, 1024).expect("read");
    assert_eq!(bytes.as_slice(), b"encoded picture");
}

#[test]
fn a_missing_file_is_not_found() {
    let scratch = Scratch::new("missing");
    assert_eq!(read(&scratch.path("none"), 1024), Err(ImageError::NotFound));
}

/// A read of `path` with the names `is_refused` refuses and an opener that counts its opens:
/// the answer, and how many opens there were.
fn read_counted(path: &str, is_refused: fn(&str) -> bool) -> (Result<(), ImageError>, usize) {
    let opens = std::cell::Cell::new(0);
    let open = |_: &Path| {
        opens.set(opens.get() + 1);
        Err(ImageError::NotFound)
    };
    let answer = read_named(path, is_refused, open, 1024, &CancelToken::new());
    (answer.map(|_| ()), opens.get())
}

/// Windows signs in to a server when a path on it is opened, so no open may come first.
#[test]
fn a_network_path_is_refused_before_the_open() {
    let is_refused = windows::names::is_refused_path;
    for path in [
        r"\\server\share\x.png",
        "//server/share/x.png",
        r"\/server\share\x.png",
        r"/\server\share\x.png",
        r"\\?\UNC\server\share\x.png",
        "//?/UNC/server/share/x.png",
        r"\\.\UNC\server\share\x.png",
        r"\??\UNC\server\share\x.png",
        r"\\server@80\share\x.png",
    ] {
        let refused = (Err(ImageError::Io), 0);
        assert_eq!(read_counted(path, is_refused), refused, "{path}");
    }
    let opened = (Err(ImageError::NotFound), 1);
    assert_eq!(read_counted(r"C:\x.png", is_refused), opened);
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
}

/// The length of a file far past the cap. NTFS gives a file its room when its length is set, so
/// there it is one byte past the cap.
const LARGE_BYTES: u64 = if cfg!(windows) {
    (32 << 20) + 1
} else {
    8 << 30
};

/// A large file with no content written (sparse on Unix systems): refused from its size before a
/// byte is read or a buffer made.
#[test]
fn a_file_past_the_cap_is_never_read_whole() {
    let scratch = Scratch::new("large");
    let path = scratch.path("large");
    File::create(&path)
        .expect("created")
        .set_len(LARGE_BYTES)
        .expect("a length");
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
