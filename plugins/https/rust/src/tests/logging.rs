use std::path::Path;

use framebind_test::plugin::assert_no_logging;

#[test]
fn no_logging_call_in_the_crate() {
    assert_no_logging(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &[]);
}
