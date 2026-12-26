//! No source file of the crate prints or logs: a request's URL, headers and body, and a reply's
//! headers and body, never reach a console or a log (rule 7).

use std::path::Path;

use framebind_test::plugin::assert_no_logging;

#[test]
fn no_logging_call_in_the_crate() {
    assert_no_logging(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &[]);
}
