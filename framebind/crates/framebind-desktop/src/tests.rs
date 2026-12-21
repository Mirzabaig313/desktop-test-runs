//! The `zero_on_free = off` check of `framebind-app.toml`, the window identity an `app!` line
//! reads at compile time, and the facade's re-exports.

use crate::{
    AppConfig, MAX_ZERO_ON_FREE_REASON_CHARS, ZeroOnFreeChoice, holds_zero_on_free_reason,
    require_zero_on_free_reason,
};

/// The check passes in const context, where `app!`'s expansion runs it: a failing check here
/// would stop this test crate from building.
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
    // Under `[app]` the line's key is `app.security.off.zero-on-free`, not the acknowledgement.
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
    // TOML reads `\b` and `\u0020` as escapes; the check takes no escape at all.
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
    // U+0085, a C1 control, as UTF-8.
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
    // In TOML the key is `t.security.off.zero-on-free`.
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
    // An inline table across lines (TOML 1.1) is read the same way.
    assert!(!holds_zero_on_free_reason(&format!(
        "table = {{\n{REASON_LINE}}}\n"
    )));
    // A one-line array closes on its own line.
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
    // A dotted key under it makes the key a table as well.
    assert!(!holds_zero_on_free_reason(&format!(
        "{REASON_LINE}security.off.zero-on-free.why = 1\n"
    )));
}

#[test]
fn the_key_under_a_later_table_is_another_key() {
    // Under `[app]` the key is `app.security.off.zero-on-free`, so the top-level line is the
    // only acknowledgement, and lines of any kind may follow a header.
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
    // The one `run` the target has: the Linux host's, the Windows host's, or the facade's own
    // on any other target.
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

/// An `app!` line built with both identity variables set: its expansion with the values given,
/// as `app!` passes `option_env!`'s.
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

/// An `app!` line whose app names its own identity, built with both variables set.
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

/// An `app!` line built with neither variable set: a plain `cargo build`.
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
    // The names `framebind build` sets (the SDK plan's C2 and SD3): a misspelt name here reads
    // no variable, and every app then builds with no identity.
    assert_eq!(crate::__title_variable!(), "FRAMEBIND_DESKTOP_TITLE");
    assert_eq!(crate::__app_id_variable!(), "FRAMEBIND_DESKTOP_APP_ID");
}

#[test]
fn the_app_line_reads_the_title_first() {
    // `__app_main!` takes the title, then the app id. A test build sets neither variable, so
    // the order is checked in the macro's text: a swapped read would give the title's value
    // the app id's check, and the compositor a title as app id.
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
