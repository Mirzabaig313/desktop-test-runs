//! No source file of the crate prints or logs: a request's URL, headers and body, and a reply's
//! headers and body, never reach a console, a log or the system's log (rule 7).
//!
//! The files are read from disk at test time, so a file added later is covered too.

use std::fs;
use std::path::{Path, PathBuf};

/// The calls that print or log, each built from two pieces so this file does not hold them:
/// the printing macros, the `log` crate, the standard streams named through `io::` or called
/// bare after a `use`, and the system's log functions on Apple systems.
const NEEDLES: [&str; 12] = [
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
    concat!("NS", "Log"),
    concat!("os_", "log"),
];

/// Every `.rs` file under `dir`, at any depth.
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

/// Whether `line` holds `needle` at the start of a name: not as the end of a longer one, so
/// `catalog::` is not a log call.
fn calls(line: &str, needle: &str) -> bool {
    line.match_indices(needle).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

#[test]
fn no_source_file_prints_or_logs() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(
        files.iter().any(|path| path.ends_with("src/engine/mod.rs")),
        "the walk reads the crate's sources: {files:?}"
    );
    let mut found = Vec::new();
    for path in &files {
        let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for (number, line) in text.lines().enumerate() {
            if NEEDLES.iter().any(|needle| calls(line, needle)) {
                found.push(format!("{}:{}", path.display(), number + 1));
            }
        }
    }
    assert_eq!(found, Vec::<String>::new(), "a call that prints or logs");
}
