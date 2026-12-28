//! No source file prints or logs: a notification's texts never reach a log.

use std::path::Path;

use framebind_test::plugin::assert_no_logging;

#[test]
fn no_source_file_prints_or_logs() {
    assert_no_logging(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &[]);
}
