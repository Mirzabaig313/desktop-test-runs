//! The other readers are tested with the Apple build, in `apple/tests`.

use std::path::Path;

use super::{is_library, package_in, program_in};

const LINE: &str = r#"{"reason":"compiler-artifact","package_id":"path+file:///work/hello/crates/hello-desktop#0.2.0","manifest_path":"/work/hello/crates/hello-desktop/Cargo.toml","target":{"kind":["bin"],"crate_types":["bin"],"name":"hello","src_path":"/work/hello/crates/hello-desktop/src/main.rs","edition":"2024","doc":false,"doctest":false,"test":true},"profile":{"opt_level":"0","debuginfo":2,"debug_assertions":true,"overflow_checks":true,"test":false},"features":[],"filenames":["/work/hello/target/debug/hello"],"executable":"/work/hello/target/debug/hello","fresh":false}"#;

#[test]
fn the_program_is_read_with_its_crate() {
    let program = program_in(LINE).expect("a program");
    assert_eq!(program.path, Path::new("/work/hello/target/debug/hello"));
    assert_eq!(
        program.manifest,
        Path::new("/work/hello/crates/hello-desktop/Cargo.toml")
    );
    assert_eq!(program.version, "0.2.0");
}

#[test]
fn a_line_with_no_program_is_passed_over() {
    for (from, to) in [
        ("compiler-artifact", "build-script-executed"),
        // cargo reports a build script as a program too.
        (r#""kind":["bin"]"#, r#""kind":["custom-build"]"#),
        (r#""kind":["bin"]"#, r#""kind":["lib"]"#),
        (
            r#""executable":"/work/hello/target/debug/hello""#,
            r#""executable":null"#,
        ),
        (r#""executable":"/work"#, r#""executable":"C:/wo\u006b"#),
        (r#""executable":"/work"#, r#""executable":"C:\\wo\rk\\"#),
        (r#""executable":"/work"#, r#""executable":"C:work"#),
        (r#""executable":"/work"#, r#""executable":"\\work"#),
        (r#""executable":"/work"#, r#""executable":"/wo\\rk"#),
        (r#""executable":"/work"#, r#""executable":"work"#),
        (r"#0.2.0", "#secret"),
    ] {
        let line = LINE.replace(from, to);
        assert_ne!(line, LINE, "{from}");
        assert_eq!(program_in(&line), None, "{to}");
    }
}

#[test]
fn a_windows_path_is_read() {
    for (reported, path) in [
        (r"C:\\work\\hello", r"C:\work\hello"),
        (r"D:/work\\hello", r"D:/work\hello"),
        (r"\\\\server\\share", r"\\server\share"),
        (r"C:\\Users\\Jørgen", r"C:\Users\Jørgen"),
    ] {
        let program = program_in(&LINE.replace("/work/hello", reported)).expect("a program");
        let wanted = format!("{path}/target/debug/hello");
        assert_eq!(program.path.to_str(), Some(wanted.as_str()));
        assert_eq!(program.version, "0.2.0");
    }
}

#[test]
fn a_library_is_known_by_its_target() {
    let library = LINE.replace(
        r#""kind":["bin"],"crate_types":["bin"],"name":"hello""#,
        r#""kind":["lib"],"crate_types":["lib"],"name":"hello_half""#,
    );
    assert!(is_library(&library, "hello_half"));
    assert!(!is_library(&library, "hello"));
    assert!(!is_library(LINE, "hello"), "a program");
    let other = library.replace("compiler-artifact", "compiler-message");
    assert!(!is_library(&other, "hello_half"));
}

const METADATA: &str = r#"{"packages":[{"name":"hello","version":"0.1.0","id":"path+file:///work/hello/crates/hello#0.1.0","description":null,"dependencies":[{"name":"hello-desktop","source":null,"req":"*"}],"targets":[{"kind":["lib"],"crate_types":["lib"],"name":"other"}],"features":{},"manifest_path":"/work/hello/crates/hello/Cargo.toml"},{"name":"hello-desktop","version":"0.2.0","id":"path+file:///work/hello/crates/hello-desktop#0.2.0","description":"of \"name\":\"hello-desktop\",\"version\":\"9.9.9\"","dependencies":[{"name":"hello","source":null,"features":[],"target":null}],"targets":[{"kind":["bin"],"crate_types":["bin"],"name":"hello","src_path":"/x","doc":false},{"kind":["custom-build"],"crate_types":["bin"],"name":"build-script-build"}],"features":{},"manifest_path":"/work/hello/crates/hello-desktop/Cargo.toml"},{"name":"last","version":"0.3.0","dependencies":[],"targets":[{"kind":["bin"],"crate_types":["bin"],"name":"last"}],"manifest_path":"/work/hello/crates/last/Cargo.toml"}],"workspace_members":[]}"#;

#[test]
fn a_package_is_read_from_the_metadata() {
    let package = package_in(METADATA, "hello-desktop").expect("a package");
    assert_eq!(package.version, "0.2.0");
    assert_eq!(package.programs, ["hello"]);
    assert_eq!(
        package.manifest,
        Path::new("/work/hello/crates/hello-desktop/Cargo.toml")
    );
    let library = package_in(METADATA, "hello").expect("a package");
    assert!(library.programs.is_empty(), "{:?}", library.programs);
    assert_eq!(package_in(METADATA, "desktop"), None);
    let windows = METADATA.replace("/work/hello/crates", r"C:\\work\\crates");
    let package = package_in(&windows, "hello-desktop").expect("a package");
    let manifest = r"C:\work\crates/hello-desktop/Cargo.toml";
    assert_eq!(package.manifest.to_str(), Some(manifest));
}

#[test]
fn a_cut_package_is_not_read() {
    let start = METADATA
        .find(r#""name":"hello-desktop","version""#)
        .expect("the package");
    let end = METADATA
        .find(r#"hello-desktop/Cargo.toml""#)
        .expect("its end");
    for length in [start + 30, start + 200, end] {
        assert_eq!(package_in(&METADATA[..length], "hello-desktop"), None);
    }
}
