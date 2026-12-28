use std::path::Path;

use framebind_test::plugin::assert_no_logging;

/// Built from two pieces, so that the scan does not find them in this file.
const C_OUTPUT: [&str; 6] = [
    concat!("sys", "log"),
    concat!("fpr", "intf"),
    concat!("DEBUG", "FUNCTION"),
    concat!("ERROR", "BUFFER"),
    concat!("ENABLE", "TRACING"),
    concat!("OutputDebug", "String"),
];

#[test]
fn no_source_file_prints_or_logs() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = assert_no_logging(&src, &C_OUTPUT);
    for nested in ["src/curl/easy.rs", "src/winhttp/request.rs"] {
        assert!(
            files.iter().any(|path| path.ends_with(nested)),
            "the walk reads the crate's nested sources: {files:?}"
        );
    }
}
