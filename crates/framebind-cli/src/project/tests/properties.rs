//! The properties reader against `java.util.Properties.load`'s rules, and the manifest reader
//! against the Gradle plugin's fixtures.
//!
//! The plugin's verdict on each fixture (`AppManifestTest`) comes from two readers: its line
//! scan (`ManifestLineScan`: a key given twice, a backslash in a key, a continued line, a
//! malformed `\u` escape) and its validator (`ManifestValidator`: every key and value). The
//! tool reads four keys before Gradle runs and leaves the rest to the plugin, so:
//!
//! | Fixture | Plugin | Tool | Why |
//! | --- | --- | --- | --- |
//! | `valid` | read | read | |
//! | `continuation-line` | refused | refused | the line scan's rule |
//! | `duplicate-key` | refused | refused | the line scan's rule |
//! | `escaped-duplicate-key` | refused | refused | the line scan's rule |
//! | `missing-id` | refused | refused | the tool needs `app.android.id` |
//! | `bad-id` | refused | refused | the tool passes the id to `adb` |
//! | `unknown-key` | refused | read | a key the tool does not read |
//! | `missing-crate` | refused | read | `app.rust.crate` is the plugin's |
//! | `plugin-entry-without-class` | refused | read | plugin keys are the plugin's |
//! | `permission-not-true` | refused | read | permission keys are the plugin's |
//! | `bad-env-name` | refused | read | `app.env.*` keys are the plugin's |
//! | `env-value-not-in-message` | refused | read | `app.env.*` values are the plugin's |
//!
//! Where the tool reads a fixture the plugin refuses, the build's Gradle step refuses it with
//! the plugin's message; the tests assert the values the tool reads are the ones
//! `Properties.load` gives.

use std::path::Path;

use super::super::properties::{LineError, LineProblem, parse};
use super::{fake_app, setup_message};
use crate::project::find;

fn value(text: &str, key: &str) -> Option<String> {
    parse(text).expect("parsed").get(key).map(str::to_owned)
}

fn refusal(text: &str) -> LineError {
    parse(text).expect_err("refused")
}

#[test]
fn windows_sdk_dir_is_unescaped() {
    assert_eq!(
        value(
            "sdk.dir=C\\:\\\\Users\\\\me\\\\AppData\\\\Local\\\\Android\\\\Sdk\n",
            "sdk.dir"
        )
        .as_deref(),
        Some(r"C:\Users\me\AppData\Local\Android\Sdk")
    );
}

#[test]
fn an_odd_backslash_run_is_a_continuation() {
    for text in ["a = b\\\n  c\n", "x = 1\na = b\\\\\\\nc\n"] {
        let line = text.lines().position(|l| l.starts_with("a ")).expect("a") + 1;
        assert_eq!(
            refusal(text),
            LineError {
                line,
                problem: LineProblem::Continued
            },
            "{text:?}"
        );
    }
    // A last line ending in a backslash continues too, onto nothing.
    assert_eq!(refusal("a = b\\").problem, LineProblem::Continued);
}

#[test]
fn an_even_backslash_run_is_not() {
    let properties = parse("a = b\\\\\nc = d\\\\\\\\\n").expect("parsed");
    assert_eq!(properties.get("a"), Some("b\\"));
    assert_eq!(properties.get("c"), Some("d\\\\"));
}

#[test]
fn a_comment_ending_in_a_backslash_continues_nothing() {
    let properties = parse("# a comment \\\na = 1\n! another \\\nb = 2\n").expect("parsed");
    assert_eq!(properties.get("a"), Some("1"));
    assert_eq!(properties.get("b"), Some("2"));
}

#[test]
fn a_unicode_escape_is_decoded() {
    assert_eq!(value("a = \\u0041\\u00e9\n", "a").as_deref(), Some("Aé"));
    assert_eq!(
        value("a = \\uD83D\\uDE00\n", "a").as_deref(),
        Some("\u{1F600}")
    );
    assert_eq!(value("\\u0061 = 1\n", "a").as_deref(), Some("1"));
    // An escaped backslash before u is a backslash and a plain u.
    assert_eq!(value("a = \\\\u12\n", "a").as_deref(), Some("\\u12"));
}

#[test]
fn a_malformed_unicode_escape_is_refused() {
    for text in [
        "a = \\u12G4\n",
        "a = \\u12\n",
        "a = \\u\n",
        "a = \\uD800\n",
        "a = \\uDE00x\n",
        "\\u00 = 1\n",
        "a = \\u०१२३\n",
    ] {
        assert_eq!(
            refusal(text),
            LineError {
                line: 1,
                problem: LineProblem::MalformedUnicodeEscape
            },
            "{text:?}"
        );
    }
}

#[test]
fn crlf_lines_read_as_lf() {
    let properties = parse("a = 1\r\nb = 2\r\nc = 3\rd = 4\r\n").expect("parsed");
    assert_eq!(properties.get("a"), Some("1"));
    assert_eq!(properties.get("b"), Some("2"));
    assert_eq!(properties.get("c"), Some("3"));
    assert_eq!(properties.get("d"), Some("4"));
    assert_eq!(refusal("a = 1\r\nb = 2\\\r\n3\r\n").line, 2);
}

#[test]
fn the_last_value_of_a_key_wins() {
    let properties = parse("a = 1\nb = 2\na = 3\n").expect("parsed");
    assert_eq!(properties.get("a"), Some("3"));
    assert_eq!(properties.repeated_key(), Some((1, 3)));
    assert_eq!(
        parse("a = 1\nb = 2\n").expect("parsed").repeated_key(),
        None
    );
}

#[test]
fn every_separator_form_reads_alike() {
    for text in [
        "a=b",
        "a = b",
        "a:b",
        "a : b",
        "a b",
        "  a\t=\tb",
        "a\u{c}b",
    ] {
        assert_eq!(value(text, "a").as_deref(), Some("b"), "{text:?}");
    }
    assert_eq!(value("a = = b", "a").as_deref(), Some("= b"));
    assert_eq!(value("a", "a").as_deref(), Some(""));
    assert_eq!(value("a =", "a").as_deref(), Some(""));
    // Properties keeps a value's trailing blanks.
    assert_eq!(value("a = b  ", "a").as_deref(), Some("b  "));
}

#[test]
fn escapes_in_keys_and_values_follow_properties() {
    let properties = parse("a\\ b = c\\td\\ne\\rf\\fg\\x\\=\\:\\ \n").expect("parsed");
    assert_eq!(properties.get("a b"), Some("c\td\ne\rf\u{c}gx=: "));
    assert_eq!(properties.escaped_key_line(), Some(1));
    assert_eq!(
        parse("a = \\\\\n").expect("parsed").escaped_key_line(),
        None
    );
}

#[test]
fn comments_and_blank_lines_hold_no_keys() {
    let properties = parse("# a = 1\n! b = 2\n\n   \n\t# c = 3\n").expect("parsed");
    assert_eq!(properties.get("a"), None);
    assert_eq!(properties.get("b"), None);
    assert_eq!(properties.get("c"), None);
    assert_eq!(properties.get("#"), None);
}

/// The text of the plugin's fixture `name`, read from the plugin's test resources. `create`'s
/// id tests read it too.
pub(crate) fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../android/build-logic/src/test/resources/manifests")
        .join(format!("{name}.properties"));
    match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => panic!("{name}: cannot be read: {error}"),
    }
}

/// Asserts the tool reads fixture `name` with the keys every fixture shares.
fn assert_read(name: &str) {
    let app = find(&fake_app(&fixture(name))).expect(name);
    assert_eq!(app.android_id, "dev.framebind.example", "{name}");
    assert_eq!(app.android_project, Path::new("/work/hello/.."), "{name}");
    assert_eq!(app.rust_workspace, Path::new("/work/hello/.."), "{name}");
    assert_eq!(app.android_module, ":app", "{name}");
}

fn refused_fixture(name: &str) -> String {
    setup_message(find(&fake_app(&fixture(name))))
}

#[test]
fn the_plugins_valid_fixture_is_read() {
    assert_read("valid");
    let properties = parse(&fixture("valid")).expect("parsed");
    assert_eq!(
        properties.get("permission.android.permission.CAMERA"),
        Some("true")
    );
}

#[test]
fn the_plugins_continuation_fixture_is_refused() {
    assert_eq!(
        refused_fixture("continuation-line"),
        "line 5 of framebind-app.properties ends in a backslash; a value continued on the next \
         line is not accepted"
    );
}

#[test]
fn the_plugins_duplicate_key_fixture_is_refused() {
    assert_eq!(
        refused_fixture("duplicate-key"),
        "line 6 of framebind-app.properties repeats a key given on line 5; give each key once"
    );
    // The properties reader alone keeps the last value, as Properties does.
    assert_eq!(
        value(&fixture("duplicate-key"), "app.rust.crate").as_deref(),
        Some("other-app-android")
    );
}

#[test]
fn the_plugins_escaped_duplicate_fixture_is_refused() {
    assert_eq!(
        refused_fixture("escaped-duplicate-key"),
        "line 7 of framebind-app.properties holds a backslash in its key; write the key \
         without escapes"
    );
    assert_eq!(
        value(&fixture("escaped-duplicate-key"), "app.rust.crate").as_deref(),
        Some("other-app-android")
    );
}

#[test]
fn the_plugins_missing_id_fixture_is_refused() {
    assert_eq!(
        refused_fixture("missing-id"),
        "framebind-app.properties has no app.android.id; add it"
    );
}

#[test]
fn the_plugins_bad_id_fixture_is_refused() {
    assert!(refused_fixture("bad-id").starts_with("app.android.id in framebind-app.properties"));
}

#[test]
fn the_plugins_unknown_key_fixture_is_read() {
    assert_read("unknown-key");
    assert_eq!(
        value(&fixture("unknown-key"), "app.android.idd").as_deref(),
        Some("dev.framebind.example")
    );
}

#[test]
fn the_plugins_missing_crate_fixture_is_read() {
    assert_read("missing-crate");
    assert_eq!(value(&fixture("missing-crate"), "app.rust.crate"), None);
}

#[test]
fn the_plugins_plugin_entry_fixture_is_read() {
    assert_read("plugin-entry-without-class");
    assert_eq!(
        value(
            &fixture("plugin-entry-without-class"),
            "plugin.framebind-plugin-demo.module"
        )
        .as_deref(),
        Some(":plugin-demo")
    );
}

#[test]
fn the_plugins_permission_fixture_is_read() {
    assert_read("permission-not-true");
    assert_eq!(
        value(
            &fixture("permission-not-true"),
            "permission.android.permission.CAMERA"
        )
        .as_deref(),
        Some("yes")
    );
}

#[test]
fn the_plugins_bad_env_name_fixture_is_read() {
    assert_read("bad-env-name");
    assert_eq!(
        value(&fixture("bad-env-name"), "app.env.api_host").as_deref(),
        Some("value-of-the-bad-name")
    );
}

#[test]
fn the_plugins_env_value_fixture_is_read() {
    assert_read("env-value-not-in-message");
    assert_eq!(
        value(&fixture("env-value-not-in-message"), "app.env.API_HOST").as_deref(),
        Some("do-not-print-this\u{7}-value")
    );
}
