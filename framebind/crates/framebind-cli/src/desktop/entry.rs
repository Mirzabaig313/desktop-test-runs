//! The Linux desktop entry, `<app id>.desktop`, and the D-Bus service file, `<app id>.service`.
//!
//! The settings are checked when they are read, so no value holds a line break or a character that
//! needs an escape. `scripts/build-desktop.sh` writes the same entry for the gallery.

use crate::project::desktop::DesktopSettings;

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

/// The service file of the app `id`. `None` when `exec` is no absolute path, or holds a character
/// that needs an escape: the bus's programs do not read escapes alike.
pub(super) fn service_text(id: &str, exec: &str) -> Option<String> {
    if !exec.starts_with('/') || exec.contains(['"', '\\', '`', '$']) {
        return None;
    }
    let exec = exec_value(exec);
    Some(format!("[D-BUS Service]\nName={id}\nExec={exec}\n"))
}

/// Quotes the program's path as the Desktop Entry Specification wants it ("The Exec key"). A
/// backslash is escaped twice: once for the quotes, once for the string.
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
