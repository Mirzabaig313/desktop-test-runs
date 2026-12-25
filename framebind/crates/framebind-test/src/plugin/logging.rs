//! The scan of a crate's Rust sources for calls that print or log (rule 7), the Rust twin of
//! `:host`'s Kotlin test fixture `MainSources`.

use std::fs;
use std::path::{Path, PathBuf};

/// The calls that print or log, each built from two pieces so this file does not hold them: the
/// printing macros, the `log` crate, and the standard streams, named through `io::` or called
/// bare after a `use`.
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

/// Checks that no `.rs` file under `src`, at any depth, holds a call that prints or logs: the
/// printing macros, `dbg!`, the `log` crate and the standard streams, and each of
/// `extra_needles` (the system's log functions of a platform half, say). Pass it the crate's
/// `src` folder, `Path::new(env!("CARGO_MANIFEST_DIR")).join("src")`.
///
/// The files are read from disk when the test runs, so a file added later is covered. Every
/// line counts, comments and strings included: a needle there fails too, which errs on the
/// strict side. A needle counts only at the start of a name, so `catalog::` is not `log::`.
/// Build each needle a crate passes from two pieces (`concat!("NS", "Log")`), so the test file
/// does not hold it.
///
/// Returns the files it read, for a test that checks the walk reached a nested one.
///
/// # Panics
///
/// When `src` or a file in it cannot be read, when the walk did not find `src/lib.rs`, or when
/// any line holds a needle; the message lists each such line as `path:line`.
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
