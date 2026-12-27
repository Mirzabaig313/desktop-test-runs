//! Which names the Windows readers refuse, decided on the text alone: no call to Windows is made.
//!
//! The rules are those of Microsoft's "Naming Files, Paths, and Namespaces"
//! (<https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file>), and a few more names,
//! refused to be safe: `COM0`, `LPT0`, `CONIN$` and `CONOUT$`.

/// The names of devices, in any case. The serial and parallel ports are in [`is_port`].
const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// Whether the file reader refuses `path` before any open: everything but a plain path on a
/// drive (`C:\x` or `C:/x`) whose parts are all names a file can have. So a network share, a
/// `\\?\` or `\\.\` path, a path from the root of the current drive and one below a drive's working
/// folder (`C:x`) are refused by their start, and a part by [`is_refused_part`]. A doubled
/// separator after the drive is one separator to Windows, and passes.
///
/// A name that is only spelled differently passes too: a short name (`C:\PROGRA~1\x.png`) or
/// another case opens the file it stands for. The asset reader refuses both.
pub(crate) fn is_refused_path(path: &str) -> bool {
    let [letter, b':', b'\\' | b'/', ..] = path.as_bytes() else {
        return true;
    };
    // The three bytes matched are ASCII, so the text after them starts at a character.
    !letter.is_ascii_alphabetic() || path[3..].split(['\\', '/']).any(is_refused_part)
}

/// Whether Windows may read `part`, a name between two separators, as something else than the
/// file of that name: it ends in a dot or a space, which Windows may drop (`..` and `.` are among
/// them), holds a character no file name has (a `:` names an NTFS stream), or names a device.
pub(crate) fn is_refused_part(part: &str) -> bool {
    part.ends_with(['.', ' ']) || part.contains(is_reserved) || is_device(part)
}

/// The characters no file name holds.
fn is_reserved(c: char) -> bool {
    c <= '\u{1f}' || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*')
}

/// Whether `part` names a device: the name before its first dot counts, without the spaces at its
/// end, so `NUL.txt` and `nul .txt` are devices too.
fn is_device(part: &str) -> bool {
    let name = part.split('.').next().unwrap_or_default();
    let name = name.trim_end_matches(' ');
    DEVICES
        .iter()
        .any(|device| name.eq_ignore_ascii_case(device))
        || is_port(name)
}

/// Whether `name` is a serial or a parallel port: `COM` or `LPT` and one digit, the raised 1, 2
/// and 3 among them.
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
