//! No source file of the crate prints or logs, so a notification's text never reaches a log.

use std::path::Path;

use framebind_test::plugin::assert_no_logging;

/// Built from two pieces, so that this file does not contain the names itself.
const SYSTEM_LOG: [&str; 2] = [concat!("NS", "Log"), concat!("os_", "log")];

#[test]
fn no_source_file_prints_or_logs() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = assert_no_logging(&src, &SYSTEM_LOG);
    assert!(
        files.iter().any(|path| path.ends_with("src/system/mod.rs")),
        "the walk reads the crate's nested sources: {files:?}"
    );
}
