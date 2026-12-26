//! The Linux desktop entry (`<app id>.desktop`), line for line what `desktop_entry` in
//! `scripts/build-desktop.sh` writes for the gallery.
//!
//! The settings' checks keep every value on its line: a title is printable ASCII with no backslash,
//! an app id letters, digits, `_` and `.`, the categories names and `;`. The program's path is one
//! `is_exec_path` took.

use crate::project::desktop::DesktopSettings;

/// The entry of the app with `settings` whose program is at `exec`.
pub(super) fn text(settings: &DesktopSettings, exec: &str) -> String {
    let DesktopSettings { title, id, .. } = settings;
    let exec = exec_value(exec);
    let categories = settings
        .categories
        .as_ref()
        .map(|list| format!("Categories={list}\n"))
        .unwrap_or_default();
    format!(
        "[Desktop Entry]\nType=Application\nName={title}\nExec={exec}\nIcon={id}\n\
         StartupWMClass={id}\nTerminal=false\n{categories}"
    )
}

/// `path` as the program of an `Exec` key (desktop entry specification, "The Exec key"): as it is
/// when it holds plain characters only, else in double quotes with a backslash before each `"`, `` ` ``,
/// `$` and `\`, and then each backslash doubled, the rule of every string.
fn exec_value(path: &str) -> String {
    let is_plain =
        |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'+' | b'-');
    if path.bytes().all(is_plain) {
        return path.to_owned();
    }
    let mut quoted = String::from("\"");
    for character in path.chars() {
        match character {
            '\\' => quoted.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(character);
            }
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}
