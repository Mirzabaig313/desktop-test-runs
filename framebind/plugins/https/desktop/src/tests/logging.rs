//! No source file of the crate prints or logs: a request's URL, headers and body, and a reply's
//! headers and body, never reach a console or a log (rule 7).

use std::path::Path;

use framebind_test::plugin::assert_no_logging;

/// The C library's, libcurl's and Windows' ways to print or trace, each built from two pieces so
/// this file does not hold them.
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
