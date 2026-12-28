//! A scan of a crate's sources for calls that print or log.

use std::fs;
use std::path::{Path, PathBuf};

/// Built from two pieces each, so that a scan of this file does not find them.
const NEEDLES: [&str; 10] = [
    concat!("print", "ln!"),
    concat!("eprint", "ln!"),
    concat!("eprint", "!"),
    concat!("print", "!"),
    concat!("db", "g!"),
    concat!("lo", "g::"),
    concat!("io::std", "err"),
    concat!("io::std", "out"),
    concat!("std", "err("),
    concat!("std", "out("),
];

/// Checks that no `.rs` file under `src` holds a call that prints or logs: the printing macros,
/// `dbg!`, the `log` crate, the standard streams, or one of `extra_needles`, such as a system's log
/// functions. Pass it `Path::new(env!("CARGO_MANIFEST_DIR")).join("src")`.
///
/// Every line counts, also comments and strings. A needle matches only at the start of a name, so
/// `catalog::` is not `log::`. Write your own needles in two pieces (`concat!("NS", "Log")`) if the
/// test is itself under `src`.
///
/// Returns the files it read.
///
/// # Panics
///
/// When a file cannot be read, when there is no `src/lib.rs`, or when a line holds a needle. The
/// message lists each such line as `path:line`.
pub fn assert_no_logging(src: &Path, extra_needles: &[&str]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    rust_files(src, &mut files);
    assert!(
        files.iter().any(|path| path.ends_with("src/lib.rs")),
        "the walk reads the crate's sources: {files:?}"
    );
    let mut found = Vec::new();
    for path in &files {
        let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for (number, line) in text.lines().enumerate() {
            let mut needles = NEEDLES.iter().chain(extra_needles);
            if needles.any(|needle| calls(line, needle)) {
                found.push(format!("{}:{}", path.display(), number + 1));
            }
        }
    }
    assert_eq!(found, Vec::<String>::new(), "a call that prints or logs");
    files
}

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

/// Whether `line` holds `needle` at the start of a name.
fn calls(line: &str, needle: &str) -> bool {
    line.match_indices(needle).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}
