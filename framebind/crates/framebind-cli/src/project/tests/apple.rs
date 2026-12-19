//! `framebind-apple.properties`: the one file of the Apple settings, read by this tool only. A
//! refusal is exit 2, names the file and the key or the line, and never quotes a value.

use std::path::{Path, PathBuf};

use crate::exit::Outcome;
use crate::project::apple::{AppleSettings, is_label, is_team_id, read_apple};
use crate::system::Os;
use crate::system::fake::FakeSystem;

const FILE: &str = "/work/hello/framebind-apple.properties";

const SETTINGS: &str = "apple.platforms = ios,mac\n\
                        apple.id = com.example.hello-app\n\
                        apple.name = Hello App\n\
                        apple.team =\n\
                        apple.crate = hello-app-apple\n";

fn fake_with(text: &str) -> FakeSystem {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.current_folder("/work/hello/crates/app")
        .file(Path::new(FILE), text.as_bytes());
    fake
}

fn folder() -> PathBuf {
    PathBuf::from("/work/hello")
}

fn read(text: &str) -> Result<Option<AppleSettings>, crate::exit::Failure> {
    read_apple(&fake_with(text), &folder())
}

fn refusal(text: &str) -> String {
    let failure = read(text).expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    failure.message().expect("a sentence").to_owned()
}

/// `SETTINGS` with the line of `key` replaced by `line`.
fn with_line(key: &str, line: &str) -> String {
    SETTINGS
        .lines()
        .map(|found| if found.starts_with(key) { line } else { found })
        .map(|found| format!("{found}\n"))
        .collect()
}

/// `SETTINGS` without the line of `key`.
fn without(key: &str) -> String {
    SETTINGS
        .lines()
        .filter(|found| !found.starts_with(key))
        .map(|found| format!("{found}\n"))
        .collect()
}

#[test]
fn a_complete_file_reads() {
    let settings = read(SETTINGS).expect("read").expect("a file");
    assert_eq!(settings.platforms.apple_list(), "ios,mac");
    assert!(!settings.platforms.android);
    assert_eq!(settings.id, "com.example.hello-app");
    assert_eq!(settings.name, "Hello App");
    assert_eq!(settings.team, "");
    assert_eq!(settings.crate_name, "hello-app-apple");
}

#[test]
fn no_file_is_no_apple_half() {
    let fake = FakeSystem::new(Os::MacOs);
    assert!(read_apple(&fake, &folder()).expect("read").is_none());
}

#[test]
fn the_team_may_be_left_out_or_named() {
    let settings = read(&without("apple.team")).expect("read").expect("a file");
    assert_eq!(settings.team, "");
    let named = with_line("apple.team", "apple.team = AB12CD34EF");
    assert_eq!(
        read(&named).expect("read").expect("a file").team,
        "AB12CD34EF"
    );
}

#[test]
fn each_other_key_is_required_and_named() {
    for key in ["apple.platforms", "apple.id", "apple.name", "apple.crate"] {
        assert_eq!(
            refusal(&without(key)),
            format!("framebind-apple.properties has no {key}; add it"),
            "{key}"
        );
        let empty = with_line(key, &format!("{key} ="));
        assert_eq!(
            refusal(&empty),
            format!("framebind-apple.properties has no {key}; add it"),
            "{key}: an empty value"
        );
    }
}

#[test]
fn each_bad_value_is_refused_naming_the_key() {
    let cases = [
        (
            "apple.platforms",
            "android",
            "apple.platforms in framebind-apple.properties is not ios, mac or ios,mac",
        ),
        (
            "apple.platforms",
            "ios,android",
            "apple.platforms in framebind-apple.properties is not ios, mac or ios,mac",
        ),
        (
            "apple.id",
            "com.example.hello_app",
            "apple.id in framebind-apple.properties is not a bundle identifier (two or more \
             names joined by dots, each a letter followed by letters, digits or hyphens)",
        ),
        (
            "apple.name",
            "<b>",
            "apple.name in framebind-apple.properties is not 1 to 50 printable ASCII characters \
             with no <, >, &, quote or backslash, and not starting with @ or ?",
        ),
        (
            "apple.team",
            "ab12cd34ef",
            "apple.team in framebind-apple.properties is not empty and not a team id of 10 \
             capital letters and digits",
        ),
        (
            "apple.crate",
            "1app",
            "apple.crate in framebind-apple.properties is not a Cargo package name",
        ),
    ];
    for (key, value, message) in cases {
        let text = with_line(key, &format!("{key} = {value}"));
        let found = refusal(&text);
        assert_eq!(found, message, "{key} = {value}");
        assert!(!found.contains(value) || value.len() < 4, "{found}");
    }
}

#[test]
fn an_unknown_key_is_refused_by_its_line() {
    let text = format!("{SETTINGS}apple.teem = AB12CD34EF\n");
    assert_eq!(
        refusal(&text),
        "line 6 of framebind-apple.properties holds a key this tool does not know"
    );
    assert_eq!(
        refusal(&format!("{SETTINGS}app.android.id = com.example.hello\n")),
        "line 6 of framebind-apple.properties holds a key this tool does not know"
    );
}

#[test]
fn line_faults_name_the_apple_file() {
    assert_eq!(
        refusal(&format!("{SETTINGS}apple.id = com.example.other\n")),
        "line 6 of framebind-apple.properties repeats a key given on line 2; give each key once"
    );
    assert_eq!(
        refusal(&SETTINGS.replace("apple.crate", r"apple\.crate")),
        "line 5 of framebind-apple.properties holds a backslash in its key; write the key \
         without escapes"
    );
    assert_eq!(
        refusal("apple.name = Hello\\\n"),
        "line 1 of framebind-apple.properties ends in a backslash; a value continued on the \
         next line is not accepted"
    );
}

#[test]
fn a_file_that_is_not_utf8_is_refused() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.file(Path::new(FILE), b"apple.name = \xff\n");
    let failure = read_apple(&fake, &folder()).expect_err("refused");
    assert_eq!(
        failure.message(),
        Some("framebind-apple.properties is not UTF-8 text; save it as UTF-8")
    );
}

#[test]
fn a_label_is_one_to_fifty_plain_characters() {
    for label in ["a", "Hello App", &"a".repeat(50), "Save 5% */ $x"] {
        assert!(is_label(label), "{label}");
    }
    for label in [
        "",
        &"a".repeat(51),
        "<b>",
        "a&b",
        "say \"x\"",
        "it's",
        "a\\b",
        "@x",
        "?x",
        " x",
        "x ",
        "caf\u{e9}",
    ] {
        assert!(!is_label(label), "{label:?}");
    }
}

#[test]
fn a_team_id_is_ten_capitals_and_digits() {
    assert!(is_team_id("AB12CD34EF"));
    for id in ["", "AB12", "ab12cd34ef", "AB12CD34E!", "AB12CD34EFG"] {
        assert!(!is_team_id(id), "{id:?}");
    }
}
