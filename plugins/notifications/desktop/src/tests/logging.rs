//! No source file prints or logs: a notification's text never reaches a log.

use std::path::Path;

use framebind_test::plugin::assert_no_logging;

/// Each built from two pieces, so this file does not hold them.
const SYSTEM_LOG: [&str; 3] = [
    concat!("Output", "DebugString"),
    concat!("sys", "log"),
    concat!("sd_", "journal"),
];

#[test]
fn no_source_file_prints_or_logs() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = assert_no_logging(&src, &SYSTEM_LOG);
    assert!(
        files.iter().any(|path| path.ends_with("src/portal/mod.rs")),
        "the walk reads the crate's nested sources: {files:?}"
    );
}
