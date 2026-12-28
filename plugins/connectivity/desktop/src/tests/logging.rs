use std::path::Path;

use framebind_test::plugin::assert_no_logging;

/// Built from two pieces, so that the scan does not find them in this file.
const SYSTEM_LOG: [&str; 3] = [
    concat!("Output", "DebugString"),
    concat!("sys", "log"),
    concat!("sd_", "journal"),
];

#[test]
fn no_source_file_prints_or_logs() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = assert_no_logging(&src, &SYSTEM_LOG);
    for nested in ["src/portal/watch.rs", "src/hint/mod.rs"] {
        assert!(
            files.iter().any(|path| path.ends_with(nested)),
            "the walk reads the crate's nested sources: {files:?}"
        );
    }
}
