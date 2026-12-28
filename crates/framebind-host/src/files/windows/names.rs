//! The names that the Windows readers refuse, checked on the text alone.
//!
//! The rules are from <https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file>, plus
//! `COM0`, `LPT0`, `CONIN$` and `CONOUT$` to be safe.

/// Matched without case. [`is_port`] has the ports.
const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// Refuses everything but `C:\x` or `C:/x` with parts that a file can have. Network shares, `\\?\`
/// and `\\.\` paths and drive-relative paths (`C:x`) all fail on their start.
///
/// A short name (`C:\PROGRA~1\x.png`) and another case pass. The asset reader refuses both.
pub(crate) fn is_refused_path(path: &str) -> bool {
    let [letter, b':', b'\\' | b'/', ..] = path.as_bytes() else {
        return true;
    };
    // These three bytes are ASCII, so slicing after them is safe.
    !letter.is_ascii_alphabetic() || path[3..].split(['\\', '/']).any(is_refused_part)
}

/// Whether Windows may read `part` as something other than the file of that name. It drops a dot or
/// space at the end (which covers `.` and `..`), `:` names an NTFS stream, and some names are
/// devices.
pub(crate) fn is_refused_part(part: &str) -> bool {
    part.ends_with(['.', ' ']) || part.contains(is_reserved) || is_device(part)
}

fn is_reserved(c: char) -> bool {
    c <= '\u{1f}' || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*')
}

/// Only the name before the first dot counts, without spaces at its end: `NUL.txt` and `nul .txt`
/// are devices.
fn is_device(part: &str) -> bool {
    let name = part.split('.').next().unwrap_or_default();
    let name = name.trim_end_matches(' ');
    DEVICES
        .iter()
        .any(|device| name.eq_ignore_ascii_case(device))
        || is_port(name)
}

/// `COM` or `LPT` and one digit. Superscript 1, 2 and 3 count too.
fn is_port(name: &str) -> bool {
    let Some((port, number)) = name.split_at_checked(3) else {
        return false;
    };
    let mut number = number.chars();
    (port.eq_ignore_ascii_case("COM") || port.eq_ignore_ascii_case("LPT"))
        && matches!(
            number.next(),
            Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}')
        )
        && number.next().is_none()
}
