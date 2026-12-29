use std::path::{Path, PathBuf};

use super::{MANIFEST, setup_message};
use crate::exit::{Failure, Outcome};
use crate::pins::{MAX_APP_ID_BYTES, MAX_WINDOW_TITLE_BYTES};
use crate::project::desktop::{DesktopSettings, is_app_id, read_desktop};
use crate::project::{find, locate};
use crate::system::Os;
use crate::system::fake::FakeSystem;

const FILE: &str = "/work/hello/framebind-desktop.properties";

const SETTINGS: &str = "desktop.platforms = linux,windows\n\
                        desktop.crate = hello-app-desktop\n\
                        desktop.title = Hello App\n\
                        desktop.id = com.example.hello_app\n";

fn fake_with(bytes: &[u8]) -> FakeSystem {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.current_folder("/work/hello/crates/app")
        .file(Path::new(FILE), bytes);
    fake
}

fn read(text: &str) -> Result<Option<DesktopSettings>, Failure> {
    read_desktop(&fake_with(text.as_bytes()), Path::new("/work/hello"))
}

fn refusal(text: &str) -> String {
    let failure = read(text).expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    failure.message().expect("a sentence").to_owned()
}

fn with_value(key: &str, value: &str) -> String {
    SETTINGS
        .lines()
        .map(|line| {
            if line.starts_with(key) {
                format!("{key} = {value}\n")
            } else {
                format!("{line}\n")
            }
        })
        .collect()
}

const TITLE_REFUSAL: &str = "desktop.title in framebind-desktop.properties is not a window \
                             title: 1 to 50 printable ASCII characters with no <, >, &, quote or \
                             backslash, not starting with @ or ?, and with no space at either end";

const ID_REFUSAL: &str = "desktop.id in framebind-desktop.properties is not an app id: 3 to 247 \
                          bytes, two or more names joined by dots, each a letter followed by \
                          letters, digits or underscores";

#[test]
fn a_complete_desktop_file_reads() {
    let settings = read(SETTINGS).expect("read").expect("a file");
    assert_eq!(settings.platforms.desktop_list(), "linux,windows");
    assert!(!settings.platforms.android && !settings.platforms.apple());
    assert_eq!(settings.crate_name, "hello-app-desktop");
    assert_eq!(settings.title, "Hello App");
    assert_eq!(settings.id, "com.example.hello_app");
    assert_eq!(settings.categories, None);
}

#[test]
fn the_categories_end_with_a_semicolon() {
    for (given, held) in [
        ("Utility", "Utility;"),
        ("Utility;", "Utility;"),
        ("Office;X-Notes;", "Office;X-Notes;"),
    ] {
        let settings = read(&format!("{SETTINGS}desktop.categories = {given}\n"));
        let settings = settings.expect("read").expect("a file");
        assert_eq!(settings.categories.as_deref(), Some(held), "{given}");
    }
}

#[test]
fn malformed_categories_are_refused() {
    for given in [
        "",
        ";",
        "Office;;Utility",
        "Two Words",
        "A=B",
        "Caf\u{e9}",
        "a/b",
    ] {
        assert_eq!(
            refusal(&format!("{SETTINGS}desktop.categories = {given}\n")),
            "desktop.categories in framebind-desktop.properties is not a list of categories: names \
             of letters, digits and hyphens joined by ;",
            "{given}"
        );
    }
}

#[test]
fn no_file_is_no_desktop_half() {
    let fake = FakeSystem::new(Os::Linux);
    let settings = read_desktop(&fake, Path::new("/work/hello")).expect("read");
    assert!(settings.is_none());
}

#[test]
fn each_desktop_key_is_required_and_named() {
    for key in [
        "desktop.platforms",
        "desktop.crate",
        "desktop.title",
        "desktop.id",
    ] {
        let wanted = format!("framebind-desktop.properties has no {key}; add it");
        let without: String = SETTINGS
            .lines()
            .filter(|line| !line.starts_with(key))
            .map(|line| format!("{line}\n"))
            .collect();
        assert_eq!(refusal(&without), wanted, "{key}");
        assert_eq!(refusal(&with_value(key, "")), wanted, "{key}: empty");
    }
}

#[test]
fn an_unknown_desktop_key_is_refused() {
    for line in [
        "desktop.titel = Hello",
        "app.android.id = com.example.hello",
    ] {
        assert_eq!(
            refusal(&format!("{SETTINGS}{line}\n")),
            "line 5 of framebind-desktop.properties holds a key this tool does not know"
        );
    }
}

#[test]
fn a_desktop_key_given_twice_is_refused() {
    assert_eq!(
        refusal(&format!("{SETTINGS}desktop.id = com.example.other\n")),
        "line 5 of framebind-desktop.properties repeats a key given on line 4; give each key once"
    );
}

#[test]
fn a_backslash_in_desktop_settings_is_refused() {
    assert_eq!(
        refusal(&SETTINGS.replace("desktop.crate", r"desktop\.crate")),
        "line 2 of framebind-desktop.properties holds a backslash in its key; write the key \
         without escapes"
    );
    // Each value would be valid once its escape is decoded.
    for value in [r"Hello\u0041", r"Hello\ App", r"Hel\lo"] {
        assert_eq!(
            refusal(&with_value("desktop.title", value)),
            "line 3 of framebind-desktop.properties holds a backslash in its value; write the \
             value without escapes",
            "{value}"
        );
    }
    let comment = format!("# a \\ in a comment\n{SETTINGS}");
    assert!(read(&comment).is_ok(), "a comment is no setting");
}

#[test]
fn a_continued_desktop_line_is_refused() {
    assert_eq!(
        refusal("desktop.title = Hello\\\n"),
        "line 1 of framebind-desktop.properties ends in a backslash; a value continued on the \
         next line is not accepted"
    );
}

#[test]
fn a_desktop_file_not_utf8_is_refused() {
    let fake = fake_with(b"desktop.title = \xff\n");
    let failure = read_desktop(&fake, Path::new("/work/hello")).expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.message(),
        Some("framebind-desktop.properties is not UTF-8 text; save it as UTF-8")
    );
}

#[test]
fn a_desktop_list_refuses_android() {
    for list in ["android", "linux,android", "mac", "ios,windows", "Linux"] {
        assert_eq!(
            refusal(&with_value("desktop.platforms", list)),
            "desktop.platforms in framebind-desktop.properties is not linux, windows or \
             linux,windows",
            "{list}"
        );
    }
}

#[test]
fn a_desktop_crate_is_a_package_name() {
    for name in ["1app", "../app", "app desktop", "--release"] {
        assert_eq!(
            refusal(&with_value("desktop.crate", name)),
            "desktop.crate in framebind-desktop.properties is not a Cargo package name",
            "{name}"
        );
    }
}

#[test]
fn a_title_with_an_ampersand_is_refused() {
    for title in [
        "Notes & Keys",
        "<b>",
        "@app",
        "?app",
        "say \"x\"",
        "caf\u{e9}",
    ] {
        assert_eq!(
            refusal(&with_value("desktop.title", title)),
            TITLE_REFUSAL,
            "{title}"
        );
    }
}

#[test]
fn a_fifty_one_byte_title_is_refused() {
    let longest = "a".repeat(MAX_WINDOW_TITLE_BYTES);
    let settings = read(&with_value("desktop.title", &longest)).expect("read");
    assert_eq!(settings.expect("a file").title, longest);
    let over = "a".repeat(MAX_WINDOW_TITLE_BYTES + 1);
    assert_eq!(refusal(&with_value("desktop.title", &over)), TITLE_REFUSAL);
}

#[test]
fn an_app_id_with_a_hyphen_is_refused() {
    assert_eq!(
        refusal(&with_value("desktop.id", "com.example.hello-app")),
        ID_REFUSAL
    );
}

#[test]
fn an_app_id_segment_starting_with_a_digit_is_refused() {
    for id in ["com.1example.hello", "com.example.1", "com.example._a"] {
        assert_eq!(refusal(&with_value("desktop.id", id)), ID_REFUSAL, "{id}");
    }
}

#[test]
fn a_one_segment_app_id_is_refused() {
    for id in ["hello", "com.", ".com", "com..hello"] {
        assert_eq!(refusal(&with_value("desktop.id", id)), ID_REFUSAL, "{id}");
    }
}

#[test]
fn an_app_id_past_its_bound_is_refused() {
    assert!(is_app_id("a.b"), "the shortest");
    let longest = format!("a.{}", "b".repeat(MAX_APP_ID_BYTES - 2));
    assert!(is_app_id(&longest));
    let over = format!("a.{}", "b".repeat(MAX_APP_ID_BYTES - 1));
    assert_eq!(refusal(&with_value("desktop.id", &over)), ID_REFUSAL);
}

#[test]
fn no_refusal_prints_the_value() {
    for (key, value) in [
        ("desktop.platforms", "zebra"),
        ("desktop.crate", "zebra/zebra"),
        ("desktop.title", "zebra & zebra"),
        ("desktop.id", "zebra"),
        ("desktop.title", r"zebra\u0041"),
        ("desktop.zebra", "zebra"),
    ] {
        let text = if SETTINGS.contains(key) {
            with_value(key, value)
        } else {
            format!("{SETTINGS}{key} = {value}\n")
        };
        let message = refusal(&text);
        assert!(!message.contains("zebra"), "{key}: {message}");
    }
}

#[test]
fn locate_finds_a_desktop_only_app() {
    let fake = fake_with(SETTINGS.as_bytes());
    assert_eq!(
        locate(&fake).expect("read"),
        Some(PathBuf::from("/work/hello"))
    );
}

#[test]
fn find_refuses_a_desktop_only_app() {
    let mut fake = fake_with(SETTINGS.as_bytes());
    assert_eq!(
        setup_message(find(&fake)),
        "framebind-app.properties is not in this app's folder, and this command works on the \
         Android half (the app has framebind-desktop.properties only); for Linux: framebind run \
         linux or framebind build linux; for Windows: framebind run windows or framebind build \
         windows"
    );
    for (list, end) in [
        (
            "windows",
            "only); for Windows: framebind run windows or framebind build windows",
        ),
        (
            "linux",
            "only); for Linux: framebind run linux or framebind build linux",
        ),
    ] {
        let text = with_value("desktop.platforms", list);
        let message = setup_message(find(&fake_with(text.as_bytes())));
        assert!(message.ends_with(end), "{list}: {message}");
    }
    assert!(setup_message(find(&fake_with(b"nonsense"))).ends_with("properties only)"));
    fake.file(
        Path::new("/work/hello/framebind-apple.properties"),
        b"apple.platforms = ios\n",
    );
    assert_eq!(
        setup_message(find(&fake)),
        "framebind-app.properties is not in this app's folder, and this command works on the \
         Android half (the app has framebind-apple.properties and framebind-desktop.properties \
         only); for its Apple half name a platform: framebind run or framebind build with mac, \
         ios-sim or ios; for Linux: framebind run linux or framebind build linux; for Windows: \
         framebind run windows or framebind build windows"
    );
    fake.file(
        Path::new("/work/hello/framebind-app.properties"),
        MANIFEST.as_bytes(),
    );
    assert!(find(&fake).is_ok(), "all three files");
}

#[test]
fn a_timestamp_server_may_be_named() {
    let timestamp = |line: &str| {
        let settings = read(&format!("{SETTINGS}{line}"));
        settings.expect("read").expect("a file").timestamp
    };
    assert_eq!(timestamp(""), None);
    for address in [
        "http://timestamp.digicert.com",
        "https://freetsa.org/tsr",
        "http://timestamp.example.com:8080/tsa/r6-advanced_1.0/~x/",
        "http://localhost/",
    ] {
        let line = format!("windows.timestamp = {address}\n");
        assert_eq!(timestamp(&line).as_deref(), Some(address));
    }
}

#[test]
fn a_timestamp_server_is_a_plain_web_address() {
    let long = format!("http://example.com/{}", "zebra".repeat(40));
    for address in [
        "",
        "zebra.example.com",
        "ftp://zebra.example.com",
        "HTTP://zebra.example.com",
        "file:///zebra",
        "http://",
        "http:///zebra",
        "http://zebra..com",
        "http://-zebra.com",
        "http://zebra-.com",
        "http://zebra_.com",
        "http://user@zebra.com",
        "http://user:zebra@example.com",
        "http://zebra.com:",
        "http://zebra.com:0",
        "http://zebra.com:+80",
        "http://zebra.com:65536",
        "http://zebra.com:80:80",
        "http://[::1]/zebra",
        "http://zebra.com/a b",
        "http://zebra.com /a",
        "http://zebra.com/?key=1",
        "http://zebra.com/%41",
        "http://zebra.com/#a",
        "http://zebra.com/\u{e9}",
        "http://zebra.com /sha1",
        &long,
    ] {
        let message = refusal(&format!("{SETTINGS}windows.timestamp = {address}\n"));
        assert!(
            message.starts_with(
                "windows.timestamp in framebind-desktop.properties is not the address of a"
            ),
            "{address}: {message}"
        );
        assert!(!message.contains("zebra"), "{address}: {message}");
    }
}
