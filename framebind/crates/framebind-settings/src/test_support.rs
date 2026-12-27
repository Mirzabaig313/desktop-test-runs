//! What the tests of several modules share.

use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

/// The file that holds one switch, `on = true`, byte by byte.
pub(crate) const ON_FILE: &[u8] = b"FBS\x01\x01\x00\x02on\x01\x01\x00\x01";

/// The file that holds no setting.
pub(crate) const EMPTY_FILE: &[u8] = b"FBS\x01\x00\x00";

/// Only a hang ends a wait of this length: every answer comes by itself.
pub(crate) const HANG: Duration = Duration::from_secs(20);

/// Runs `wait` on a thread of its own and hands on its answer, or fails the test after [`HANG`].
pub(crate) fn within<T: Send + 'static>(
    what: &str,
    wait: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (answers, answer) = channel();
    thread::spawn(move || {
        let _ = answers.send(wait());
    });
    answer
        .recv_timeout(HANG)
        .unwrap_or_else(|error| panic!("{what} gave no answer: {error}"))
}

/// An empty folder of this test alone, removed with what is in it when the value drops.
pub(crate) struct TemporaryFolder(PathBuf);

impl TemporaryFolder {
    pub(crate) fn new() -> TemporaryFolder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let count = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("framebind-settings-test-{}-{count}", process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).expect("a new folder for the test");
        TemporaryFolder(path)
    }
}

impl Deref for TemporaryFolder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TemporaryFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The names in `folder`, sorted.
pub(crate) fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .expect("the folder is there")
        .map(|entry| entry.expect("an entry").file_name())
        .map(|name| name.into_string().expect("a name in UTF-8"))
        .collect();
    names.sort_unstable();
    names
}
