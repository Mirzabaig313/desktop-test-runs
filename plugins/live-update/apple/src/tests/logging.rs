//! No source file prints or logs: a live update's text never reaches a log.

use std::path::Path;

use framebind_test::plugin::assert_no_logging;

/// Each built from two pieces, so this file does not hold them.
const SYSTEM_LOG: [&str; 2] = [concat!("NS", "Log"), concat!("os_", "log")];

#[test]
fn no_source_file_prints_or_logs() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = assert_no_logging(&src, &SYSTEM_LOG);
    assert!(
        files.iter().any(|path| path.ends_with("src/shim/mod.rs")),
        "the walk reads the crate's nested sources: {files:?}"
    );
}
