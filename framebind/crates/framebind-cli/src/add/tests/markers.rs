//! The marked blocks: only the text between the markers changes, a missing or doubled marker is
//! refused naming the file, and a path reaches a Gradle file with `/` and its specials escaped.

use std::path::Path;

use crate::add::markers::{gradle_string, insert};
use crate::exit::Outcome;
use crate::system::Os;

const FILE: &str = "settings.gradle.kts";

const SETTINGS: &str = "rootProject.name = \"hello\"\n\
                        include(\":app\")\n\
                        // framebind add: plugins begin\n\
                        // framebind add: plugins end\n";

const DEPENDENCIES: &str = "dependencies {\n    \
                            implementation(\"dev.framebind:host:0.1.0\")\n    \
                            // framebind add: plugins begin\n    \
                            // framebind add: plugins end\n\
                            }\n";

fn lines(text: &[&str]) -> Vec<String> {
    text.iter().map(|line| (*line).to_owned()).collect()
}

fn refused(text: &str) -> String {
    let failure = insert(text, FILE, &lines(&["include(\":x\")"])).expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    failure.message().unwrap_or_default().to_owned()
}

#[test]
fn only_text_between_markers_changes() {
    let before = "// a comment that names // framebind add: plugins begin in passing\n\
                  rootProject.name = \"hello\"\n  \t\n";
    let after = "\n// the end, with no line feed";
    let text = format!(
        "{before}// framebind add: plugins begin\ninclude(\":old\")\n\
         // framebind add: plugins end{after}"
    );
    let written = insert(&text, FILE, &lines(&["include(\":new\")", "line two"])).expect("ok");
    assert_eq!(
        written,
        format!(
            "{before}// framebind add: plugins begin\ninclude(\":old\")\ninclude(\":new\")\n\
             line two\n// framebind add: plugins end{after}"
        )
    );
}

#[test]
fn new_lines_take_the_begin_markers_indent() {
    let written = insert(
        DEPENDENCIES,
        FILE,
        &lines(&["implementation(project(\":plugin-a\"))"]),
    )
    .expect("ok");
    assert_eq!(
        written,
        "dependencies {\n    implementation(\"dev.framebind:host:0.1.0\")\n    \
         // framebind add: plugins begin\n    implementation(project(\":plugin-a\"))\n    \
         // framebind add: plugins end\n}\n"
    );
}

#[test]
fn a_line_in_the_block_is_kept_once() {
    let once = insert(SETTINGS, FILE, &lines(&["include(\":a\")", "b"])).expect("first");
    let twice = insert(&once, FILE, &lines(&["include(\":a\")", "b", "c"])).expect("second");
    assert_eq!(
        twice,
        SETTINGS.replace(
            "// framebind add: plugins end",
            "include(\":a\")\nb\nc\n// framebind add: plugins end"
        )
    );
}

#[test]
fn a_missing_end_marker_is_setup() {
    let text = SETTINGS.replace("// framebind add: plugins end\n", "");
    assert_eq!(
        refused(&text),
        "settings.gradle.kts does not hold the lines // framebind add: plugins begin and // \
         framebind add: plugins end once each, in that order; put back the pair framebind \
         create writes"
    );
}

#[test]
fn a_doubled_or_missing_begin_marker_is_setup() {
    let no_begin = SETTINGS.replace("// framebind add: plugins begin\n", "");
    let two_begins = format!("// framebind add: plugins begin\n{SETTINGS}");
    let two_ends = format!("{SETTINGS}// framebind add: plugins end\n");
    let swapped = "// framebind add: plugins end\n// framebind add: plugins begin\n";
    let neither = "include(\":app\")\n";
    for text in [no_begin.as_str(), &two_begins, &two_ends, swapped, neither] {
        assert!(
            refused(text).starts_with("settings.gradle.kts does not hold the lines"),
            "{text}"
        );
    }
}

#[test]
fn crlf_files_keep_their_markers_found() {
    let text = SETTINGS.replace('\n', "\r\n");
    let written = insert(&text, FILE, &lines(&["include(\":a\")"])).expect("found");
    assert_eq!(
        written,
        "rootProject.name = \"hello\"\r\ninclude(\":app\")\r\n\
         // framebind add: plugins begin\r\ninclude(\":a\")\r\n\
         // framebind add: plugins end\r\n"
    );
}

/// The new lines take the begin line's own ending, so a file keeps one kind of line ending.
#[test]
fn new_lines_end_as_the_begin_line_does() {
    let begin_crlf = SETTINGS.replace("plugins begin\n", "plugins begin\r\n");
    let written = insert(&begin_crlf, FILE, &lines(&["a"])).expect("found");
    assert!(
        written.contains("plugins begin\r\na\r\n// framebind"),
        "{written:?}"
    );
    let written = insert(SETTINGS, FILE, &lines(&["a"])).expect("found");
    assert!(
        written.contains("plugins begin\na\n// framebind"),
        "{written:?}"
    );
}

#[test]
fn a_windows_path_is_written_with_slashes() {
    let path = Path::new(r"..\..\plugins\star-rating\android");
    assert_eq!(
        gradle_string(Os::Windows, path).expect("written"),
        "../../plugins/star-rating/android"
    );
    let drive = Path::new(r"D:\plugins\star-rating\android");
    assert_eq!(
        gradle_string(Os::Windows, drive).expect("written"),
        "D:/plugins/star-rating/android"
    );
}

#[test]
fn kotlin_string_specials_are_escaped() {
    let path = Path::new(r#"../my "plugins"/$HOME/a\b"#);
    assert_eq!(
        gradle_string(Os::MacOs, path).expect("written"),
        r#"../my \"plugins\"/\$HOME/a\\b"#
    );
}

#[test]
fn a_path_with_a_line_break_is_refused() {
    for os in Os::ALL {
        let failure = gradle_string(os, Path::new("../plugins\n/x")).expect_err("refused");
        assert_eq!(failure.outcome(), Outcome::Setup);
        assert_eq!(
            failure.message(),
            Some(
                "the path from the Gradle root to the plugin's android folder holds a line \
                 break or another control character, which a Gradle file cannot hold"
            )
        );
    }
}

/// A path that is not UTF-8 exists only on Unix (`OsStr::from_bytes`), so this test is Unix only
/// by design; lane K's Windows job covers Windows, where every path the tool reads is UTF-16.
#[cfg(unix)]
#[test]
fn a_path_that_is_not_utf8_is_refused() {
    use std::os::unix::ffi::OsStrExt;
    let path = Path::new(std::ffi::OsStr::from_bytes(b"../plugins/\xff/android"));
    let failure = gradle_string(Os::Linux, path).expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.message(),
        Some(
            "the path from the Gradle root to the plugin's android folder is not UTF-8, which a \
             Gradle file cannot hold"
        )
    );
}
