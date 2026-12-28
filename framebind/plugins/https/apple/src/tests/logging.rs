use std::path::Path;

use framebind_test::plugin::assert_no_logging;

/// Built from two pieces, so that the scan does not find them in this file.
const SYSTEM_LOG: [&str; 2] = [concat!("NS", "Log"), concat!("os_", "log")];

#[test]
fn no_source_file_prints_or_logs() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = assert_no_logging(&src, &SYSTEM_LOG);
    assert!(
        files.iter().any(|path| path.ends_with("src/engine/mod.rs")),
        "the walk reads the crate's nested sources: {files:?}"
    );
}
