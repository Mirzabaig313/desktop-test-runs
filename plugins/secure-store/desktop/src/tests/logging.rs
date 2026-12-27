//! No source file of the crate prints or logs: a secret, a name and a service's message never reach
//! a console or a log.

use std::path::Path;

use framebind_test::plugin::assert_no_logging;

/// The system's log functions, each built from two pieces so this file does not hold them.
const SYSTEM_LOG: [&str; 2] = [concat!("sys", "log"), concat!("sd_", "journal")];

#[test]
fn no_source_file_prints_or_logs() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = assert_no_logging(&src, &SYSTEM_LOG);
    let has_nested = files
        .iter()
        .any(|path| path.ends_with("src/service/items.rs"));
    assert!(has_nested, "the walk reads the nested sources: {files:?}");
}
