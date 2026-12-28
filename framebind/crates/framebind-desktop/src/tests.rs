//! Tests of the `zero_on_free = off` check, the window identity and the re-exports.

use crate::{
    AppConfig, MAX_ZERO_ON_FREE_REASON_CHARS, ZeroOnFreeChoice, holds_zero_on_free_reason,
    require_zero_on_free_reason,
};

/// The check passes in a const context, where `app!` runs it.
const _: () = require_zero_on_free_reason("security.off.zero-on-free = \"a test fixture\"\n");

#[test]
fn a_reason_line_passes_the_check() {
    let text = "security.off.zero-on-free = \"the app's allocator wipes on free\"\n";
    assert!(holds_zero_on_free_reason(text));
    require_zero_on_free_reason(text);
}

#[test]
fn a_reason_after_comments_and_keys_passes() {
    let text = "# The app's desktop manifest.\r\n\
                other.key = 1\r\n\
                \r\n\
                \tsecurity.off.zero-on-free\t=\t\"measured\" # since 2026\r\n";
    assert!(holds_zero_on_free_reason(text));
}

#[test]
fn an_empty_reason_is_refused() {
    assert!(!holds_zero_on_free_reason(
        "security.off.zero-on-free = \"\"\n"
    ));
}

#[test]
fn a_blank_reason_is_refused() {
    assert!(!holds_zero_on_free_reason(
        "security.off.zero-on-free = \"   \"\n"
    ));
}

#[test]
fn a_missing_key_is_refused() {
    assert!(!holds_zero_on_free_reason(""));
    assert!(!holds_zero_on_free_reason("other.key = \"a reason\"\n"));
}

#[test]
fn a_commented_key_is_refused() {
    assert!(!holds_zero_on_free_reason(
        "# security.off.zero-on-free = \"a reason\"\n"
    ));
}

#[test]
fn a_longer_key_is_refused() {
    assert!(!holds_zero_on_free_reason(
        "security.off.zero-on-free-later = \"a reason\"\n"
    ));
}

#[test]
fn a_comment_as_the_value_is_refused() {
    assert!(!holds_zero_on_free_reason(
        "security.off.zero-on-free = # \"a reason\"\n"
    ));
}

#[test]
fn a_key_under_a_table_is_refused() {
    // The key is `app.security.off.zero-on-free` here.
    assert!(!holds_zero_on_free_reason(
        "[app]\nsecurity.off.zero-on-free = \"a reason\"\n"
    ));
}

#[test]
fn an_unclosed_or_escaped_value_is_refused() {
    assert!(!holds_zero_on_free_reason(
        "security.off.zero-on-free = \"a reason\n\"\n"
    ));
    assert!(!holds_zero_on_free_reason(
        "security.off.zero-on-free = \"a \\\" reason\"\n"
    ));
    // The check takes no TOML escapes.
    assert!(!holds_zero_on_free_reason(
        "security.off.zero-on-free = \"a\\b\"\n"
    ));
    assert!(!holds_zero_on_free_reason(
        "security.off.zero-on-free = \"\\u0020\"\n"
    ));
    assert!(!holds_zero_on_free_reason(
        "security.off.zero-on-free = \"a reason\" trailing\n"
    ));
}

#[test]
fn a_control_character_in_the_reason_is_refused() {
    assert!(!holds_zero_on_free_reason(
        "security.off.zero-on-free = \"a\treason\"\n"
    ));
    assert!(!holds_zero_on_free_reason(
        "security.off.zero-on-free = \"a\u{7f}reason\"\n"
    ));
    // A C1 control character.
    assert!(!holds_zero_on_free_reason(
        "security.off.zero-on-free = \"a\u{85}reason\"\n"
    ));
}

#[test]
fn a_reason_over_the_limit_is_refused() {
    let line = |chars: usize| format!("security.off.zero-on-free = \"{}\"\n", "é".repeat(chars));
    assert!(holds_zero_on_free_reason(&line(
        MAX_ZERO_ON_FREE_REASON_CHARS
    )));
    assert!(!holds_zero_on_free_reason(&line(
        MAX_ZERO_ON_FREE_REASON_CHARS + 1
    )));
}

const REASON_LINE: &str = "security.off.zero-on-free = \"measured\"\n";

#[test]
fn a_byte_order_mark_before_the_line_passes() {
    assert!(holds_zero_on_free_reason(&format!("\u{FEFF}{REASON_LINE}")));
    assert!(holds_zero_on_free_reason(&format!(
        "\u{FEFF}# manifest\n{REASON_LINE}"
    )));
}

#[test]
fn a_table_after_a_byte_order_mark_is_refused() {
    assert!(!holds_zero_on_free_reason(&format!(
        "\u{FEFF}[t]\n{REASON_LINE}"
    )));
}

#[test]
fn a_line_inside_a_multi_line_string_is_refused() {
    assert!(!holds_zero_on_free_reason(&format!(
        "note = \"\"\"\n{REASON_LINE}\"\"\"\n"
    )));
    assert!(!holds_zero_on_free_reason(&format!(
        "note = '''\n{REASON_LINE}'''\n"
    )));
}

#[test]
fn a_line_inside_a_multi_line_array_is_refused() {
    assert!(!holds_zero_on_free_reason(&format!(
        "list = [\n{REASON_LINE}]\n"
    )));
    assert!(!holds_zero_on_free_reason(&format!(
        "list = [[1, 2],\n{REASON_LINE}]\n"
    )));
    // TOML 1.1 allows an inline table across lines.
    assert!(!holds_zero_on_free_reason(&format!(
        "table = {{\n{REASON_LINE}}}\n"
    )));
    assert!(holds_zero_on_free_reason(&format!(
        "list = [1, [2]]\n{REASON_LINE}"
    )));
}

#[test]
fn a_line_that_is_not_toml_is_refused() {
    assert!(!holds_zero_on_free_reason(&format!(
        "garbage ][\n{REASON_LINE}"
    )));
    assert!(!holds_zero_on_free_reason(&format!("= 1\n{REASON_LINE}")));
}

#[test]
fn a_second_definition_of_the_key_is_refused() {
    let empty = "security.off.zero-on-free = \"\"\n";
    assert!(!holds_zero_on_free_reason(&format!("{empty}{REASON_LINE}")));
    assert!(!holds_zero_on_free_reason(&format!(
        "{REASON_LINE}{REASON_LINE}"
    )));
    assert!(!holds_zero_on_free_reason(&format!("{REASON_LINE}{empty}")));
    // This makes the key a table.
    assert!(!holds_zero_on_free_reason(&format!(
        "{REASON_LINE}security.off.zero-on-free.why = 1\n"
    )));
}

#[test]
fn the_key_under_a_later_table_is_another_key() {
    assert!(holds_zero_on_free_reason(&format!(
        "{REASON_LINE}[app]\n{REASON_LINE}description = \"\"\"\nfree text\n\"\"\"\n"
    )));
}

#[test]
#[should_panic(expected = "framebind-app.toml holds no `security.off.zero-on-free")]
fn the_refusal_names_the_file_and_the_key() {
    require_zero_on_free_reason("security.off.zero-on-free = \"\"\n");
}

#[test]
fn the_facade_reexports_one_host_per_target() {
    let run: fn(fn() -> AppConfig, ZeroOnFreeChoice) -> i32 = crate::run;
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        fn plain() -> AppConfig {
            AppConfig::new(framebind_gallery::gallery)
        }
        assert_eq!(
            run(plain, ZeroOnFreeChoice::On),
            crate::UNSUPPORTED_PLATFORM_EXIT_CODE
        );
    }
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let _ = run;
}

/// An `app!` line built with both identity variables set.
#[expect(dead_code, reason = "the line's `fn main` runs only in a binary")]
mod declared_app {
    use crate::{AppConfig, WindowIdentity, ZeroOnFreeChoice};

    crate::__app_main!(
        || AppConfig::new(framebind_gallery::gallery),
        ZeroOnFreeChoice::On,
        Some("Framebind Gallery"),
        Some("dev.framebind.gallery"),
    );

    #[test]
    fn the_variables_reach_the_config() {
        let identity = __framebind_desktop_app().window_identity();
        assert_eq!(
            identity,
            Some(WindowIdentity::new(
                "Framebind Gallery",
                "dev.framebind.gallery"
            ))
        );
        assert_eq!(FRAMEBIND_ZERO_ON_FREE, ZeroOnFreeChoice::On);
    }
}

/// An `app!` line whose app sets its own identity too.
#[expect(dead_code, reason = "the line's `fn main` runs only in a binary")]
mod own_identity {
    use crate::{AppConfig, WindowIdentity, ZeroOnFreeChoice};

    const OWN: WindowIdentity = WindowIdentity::new("Own Title", "dev.example.own");

    crate::__app_main!(
        || AppConfig::new(framebind_gallery::gallery).with_window_identity(OWN),
        ZeroOnFreeChoice::On,
        Some("Framebind Gallery"),
        Some("dev.framebind.gallery"),
    );

    #[test]
    fn an_apps_own_identity_wins() {
        assert_eq!(__framebind_desktop_app().window_identity(), Some(OWN));
    }
}

/// An `app!` line built by a plain `cargo build`.
#[expect(dead_code, reason = "the line's `fn main` runs only in a binary")]
mod no_variables {
    use crate::{AppConfig, ZeroOnFreeChoice};

    crate::__app_main!(
        || AppConfig::new(framebind_gallery::gallery),
        ZeroOnFreeChoice::On,
        None,
        None,
    );

    #[test]
    fn no_variables_give_no_identity() {
        assert_eq!(__framebind_desktop_app().window_identity(), None);
    }
}

#[test]
#[should_panic(expected = "set both FRAMEBIND_DESKTOP_TITLE and FRAMEBIND_DESKTOP_APP_ID")]
fn a_title_without_an_app_id_is_refused() {
    let _ = crate::__declared_identity(Some("Notes"), None);
}

#[test]
#[should_panic(expected = "set both FRAMEBIND_DESKTOP_TITLE and FRAMEBIND_DESKTOP_APP_ID")]
fn an_app_id_without_a_title_is_refused() {
    let _ = crate::__declared_identity(None, Some("dev.example.notes"));
}

#[test]
fn a_bad_variable_is_refused_without_its_value() {
    for (title, app_id, variable) in [
        (
            "Notes & Keys",
            "dev.example.notes",
            "FRAMEBIND_DESKTOP_TITLE",
        ),
        ("Notes", "dev.2example.notes", "FRAMEBIND_DESKTOP_APP_ID"),
    ] {
        let refusal =
            std::panic::catch_unwind(|| crate::__declared_identity(Some(title), Some(app_id)))
                .expect_err("a bad value is refused");
        let message = refusal.downcast_ref::<&str>().copied().unwrap_or_default();
        assert!(message.starts_with(variable), "{message}");
        assert!(
            !message.contains("Notes") && !message.contains("example"),
            "{message}"
        );
    }
}

#[test]
fn the_variable_names_are_the_build_tools() {
    // `framebind build` sets these names. With another name here, every app would build without an
    // identity.
    assert_eq!(crate::__title_variable!(), "FRAMEBIND_DESKTOP_TITLE");
    assert_eq!(crate::__app_id_variable!(), "FRAMEBIND_DESKTOP_APP_ID");
}

#[test]
fn the_app_line_reads_the_title_first() {
    // A test build sets neither variable, so the order is checked in the source text.
    let source = include_str!("lib.rs");
    let title = source
        .find("option_env!($crate::__title_variable!())")
        .expect("app! reads the title variable");
    let app_id = source
        .find("option_env!($crate::__app_id_variable!())")
        .expect("app! reads the app id variable");
    assert!(title < app_id);
    assert_eq!(source.matches("option_env!(").count(), 2);
}
