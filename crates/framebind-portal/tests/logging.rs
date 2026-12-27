//! No source file of the crate prints or logs: the text of a notification never reaches a console,
//! a log or the system's log (rule 7). The plugins' own scans do not read this crate.

use std::path::Path;

use framebind_test::plugin::assert_no_logging;

/// The systems' log functions, each built from two pieces so this file does not hold them.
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
        files
            .iter()
            .any(|path| path.ends_with("src/notification/text/mod.rs")),
        "the walk reads the crate's nested sources: {files:?}"
    );
}
