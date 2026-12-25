//! The plugin descriptor: its four keys, and each refusal naming the key or the line.

use crate::add::descriptor::{Descriptor, parse};
use crate::exit::{Failure, Outcome};

const GOOD: &str = "plugin.crate = star-rating\n\
                    plugin.rust = rust\n\
                    plugin.android = android\n\
                    plugin.class = org.example.starrating.StarRatingPlugin\n";

/// `GOOD` with the line of `key` replaced by `key = value`.
fn with(key: &str, value: &str) -> String {
    GOOD.lines()
        .map(|line| {
            if line.starts_with(&format!("{key} ")) {
                format!("{key} = {value}\n")
            } else {
                format!("{line}\n")
            }
        })
        .collect()
}

fn refusal(text: &str) -> Failure {
    let failure = parse(text).expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup, "{text}");
    failure
}

fn message(text: &str) -> String {
    refusal(text).message().unwrap_or_default().to_owned()
}

#[test]
fn the_four_keys_are_read() {
    assert_eq!(
        parse(GOOD).expect("read"),
        Descriptor {
            crate_name: "star-rating".to_owned(),
            rust: "rust".to_owned(),
            android: "android".to_owned(),
            class: "org.example.starrating.StarRatingPlugin".to_owned(),
        }
    );
}

#[test]
fn an_unknown_key_is_refused() {
    let text = format!("{GOOD}plugin.permission = android.permission.CAMERA\n");
    assert_eq!(
        message(&text),
        "line 5 of framebind-plugin.properties holds a key framebind add does not know; the \
         keys are plugin.crate, plugin.rust, plugin.android and plugin.class"
    );
}

#[test]
fn a_missing_or_empty_key_is_refused() {
    let missing: String = GOOD
        .lines()
        .filter(|line| !line.starts_with("plugin.class"))
        .map(|line| format!("{line}\n"))
        .collect();
    let expected = "framebind-plugin.properties has no plugin.class; add it";
    assert_eq!(message(&missing), expected);
    assert_eq!(message(&with("plugin.class", "")), expected);
}

#[test]
fn a_repeated_or_escaped_key_is_refused() {
    let repeated = format!("{GOOD}plugin.rust = other\n");
    assert_eq!(
        message(&repeated),
        "line 5 of framebind-plugin.properties repeats a key given on line 2; give each key once"
    );
    let escaped = GOOD.replace("plugin.rust", "plugin\\.rust");
    assert!(
        message(&escaped).starts_with("line 2 of framebind-plugin.properties holds a backslash"),
        "{escaped}"
    );
}

#[test]
fn a_path_leaving_the_folder_is_refused() {
    let expected = |key: &str| {
        format!(
            "{key} in framebind-plugin.properties is not a folder inside the plugin's folder: \
             write names joined by /, each of letters, digits, ., - or _, and none of them . or .."
        )
    };
    for key in ["plugin.rust", "plugin.android"] {
        for path in [
            "..",
            "../outside",
            "rust/../../outside",
            "/etc",
            "rust//src",
            "rust/",
            ".",
            // A properties value writes a backslash as two.
            r"C:\\Windows",
            "C:rust",
            r"\\\\server\\share",
            r"rust\\src",
            "ru st",
        ] {
            assert_eq!(message(&with(key, path)), expected(key), "{key} = {path}");
        }
    }
}

#[test]
fn a_nested_relative_folder_passes() {
    let descriptor = parse(&with("plugin.android", "kotlin/android-1.0_x")).expect("read");
    assert_eq!(descriptor.android, "kotlin/android-1.0_x");
}

#[test]
fn a_lowercase_class_segment_passes_the_plugin_rule() {
    for class in ["org.example.starrating.starRating", "_Plugin", "a.b_1.C2"] {
        let descriptor = parse(&with("plugin.class", class)).expect(class);
        assert_eq!(descriptor.class, class);
    }
}

#[test]
fn a_class_outside_the_plugin_rule_is_refused() {
    for class in [
        "org.example.Outer$Inner",
        "org.example.",
        ".Plugin",
        "1st.Plugin",
        "org..Plugin",
        "org.example.Star Rating",
    ] {
        assert_eq!(
            message(&with("plugin.class", class)),
            "plugin.class in framebind-plugin.properties is not a top-level Java or Kotlin \
             class name (names joined by dots, each a letter or _ followed by letters, digits \
             or _; no $)",
            "{class}"
        );
    }
}

#[test]
fn a_crate_name_with_a_dot_is_refused() {
    for name in [
        "star.rating",
        "1star",
        "-star",
        "star rating",
        "star/rating",
        "_star",
    ] {
        assert_eq!(
            message(&with("plugin.crate", name)),
            "plugin.crate in framebind-plugin.properties is not a Cargo package name (a \
             letter, then letters, digits, - or _)",
            "{name}"
        );
    }
}

/// The characters that would end a Kotlin string or a Gradle call, a line break written as a
/// properties escape, a NUL and non-ASCII letters: each is refused by the key's own rule.
#[test]
fn characters_that_break_gradle_lines_are_refused() {
    let crate_message = "plugin.crate in framebind-plugin.properties is not a Cargo package name \
                         (a letter, then letters, digits, - or _)";
    for name in ["star\"rating", "star)rating", "star\\u000arating", "stär"] {
        assert_eq!(
            message(&with("plugin.crate", name)),
            crate_message,
            "{name}"
        );
    }
    let class_message = "plugin.class in framebind-plugin.properties is not a top-level Java or \
                         Kotlin class name (names joined by dots, each a letter or _ followed by \
                         letters, digits or _; no $)";
    for class in [
        "org.example.\"Star",
        "org.example.Star\\nRating",
        "org.example.Étoile",
    ] {
        assert_eq!(
            message(&with("plugin.class", class)),
            class_message,
            "{class}"
        );
    }
    let path_message = "plugin.rust in framebind-plugin.properties is not a folder inside the \
                        plugin's folder: write names joined by /, each of letters, digits, ., - \
                        or _, and none of them . or ..";
    for path in ["rüst", "rust\\u0000", "rust\")"] {
        assert_eq!(message(&with("plugin.rust", path)), path_message, "{path}");
    }
}

/// Kotlin reserves the names made only of underscores (`_`, `__`), so such a class part could
/// not be written into `FramebindPlugins.kt`.
#[test]
fn an_underscore_only_class_part_is_refused() {
    for class in ["org._.StarPlugin", "__.StarPlugin", "org.example.___"] {
        assert_eq!(
            message(&with("plugin.class", class)),
            "plugin.class in framebind-plugin.properties has a name made only of underscores, \
             which Kotlin reserves",
            "{class}"
        );
    }
    assert!(parse(&with("plugin.class", "org._example.Star_")).is_ok());
}
