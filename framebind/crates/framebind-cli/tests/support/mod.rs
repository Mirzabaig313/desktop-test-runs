//! What the integration tests share: each `tests/*.rs` is a crate of its own, and this module is
//! the one copy they include (`mod support;`).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A folder of its own under the system's temporary folder, removed with what it holds when it
/// drops.
pub struct TempFolder {
    pub path: PathBuf,
}

impl TempFolder {
    /// Creates `<temp>/framebind-cli-<name>-<process>-<count>`.
    pub fn new(name: &str) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "framebind-cli-{name}-{}-{count}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("the temporary folder is created");
        Self { path }
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.path));
    }
}
