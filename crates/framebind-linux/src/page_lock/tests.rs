use std::io::Write;
use std::process::{Command, Stdio};

use super::GLIBC;

/// The C compiler that reads the system's headers: `CC` when set, else `cc`, which a Rust
/// build on `linux-gnu` needs as its linker anyway.
fn c_compiler() -> String {
    std::env::var("CC").unwrap_or_else(|_| String::from("cc"))
}

#[test]
fn the_linux_constants_match_the_headers() {
    // `cc -E` does not expand an enum entry (`_SC_PAGESIZE` is one), so the compiler checks
    // each value with a static assertion instead; nothing is written to disk.
    let source = format!(
        "#include <sys/resource.h>\n\
         #include <unistd.h>\n\
         _Static_assert(RLIMIT_MEMLOCK == {}, \"RLIMIT_MEMLOCK\");\n\
         _Static_assert(_SC_PAGESIZE == {}, \"_SC_PAGESIZE\");\n\
         _Static_assert(RLIM_INFINITY == {}ULL, \"RLIM_INFINITY\");\n",
        GLIBC.rlimit_memlock, GLIBC.sc_pagesize, GLIBC.rlim_infinity
    );
    let mut compiler = Command::new(c_compiler())
        .args(["-x", "c", "-fsyntax-only", "-"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("a C compiler and the C library's headers are installed");
    compiler
        .stdin
        .take()
        .expect("stdin is piped above")
        .write_all(source.as_bytes())
        .expect("the compiler reads its input");
    let output = compiler
        .wait_with_output()
        .expect("the compiler runs to its end");
    assert!(
        output.status.success(),
        "a constant differs from the headers:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
