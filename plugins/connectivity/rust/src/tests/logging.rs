//! No source file of the crate prints or logs: the network's state and the messages that carry it
//! never reach a console or a log (rule 7).

use std::path::Path;

use framebind_test::plugin::assert_no_logging;

#[test]
fn no_source_file_prints_or_logs() {
    assert_no_logging(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &[]);
}
