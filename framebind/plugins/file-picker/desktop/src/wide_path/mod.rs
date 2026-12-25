//! The path of the file the user picked, from the text the shell gives. The text comes from code
//! this crate does not control, so anything but the plain path of a file on a drive or a network
//! share is refused.

use std::fmt;

use zeroize::Zeroizing;

/// The longest path the wide functions take, in UTF-16 units with the prefix and the NUL
/// (`CreateFileW`, Microsoft's page).
pub(crate) const MAX_PATH_UNITS: usize = 32_767;

/// Starts a path that Windows hands to the file system as it is ("Naming Files, Paths, and
/// Namespaces", Microsoft's page): it can be long, and a name such as `NUL` or `COM1` in it is a
/// file's, not a device's.
const VERBATIM: &[u8] = br"\\?\";
/// Follows [`VERBATIM`] for a path on a network share, in place of its two backslashes.
const VERBATIM_SHARE: &[u8] = br"UNC\";
const SHARE: &[u8] = br"\\";

/// The names after a server's that lead to its pipes and mailslots, not to files.
const NOT_FILE_SHARES: [&[u8]; 3] = [b"pipe", b"mailslot", b"ipc$"];

const BACKSLASH: u16 = b'\\' as u16;
const DOT: u16 = b'.' as u16;

/// The absolute path of a picked file, as UTF-16 units that need not be valid text, after
/// `\\?\` and with a final NUL. It is wiped when it drops. `Debug` shows its length only.
pub(crate) struct WidePath(Zeroizing<Vec<u16>>);

impl WidePath {
    /// The path the shell gave as `units`, without a NUL: `C:\…`, `\\server\share\…`, or either
    /// after `\\?\`.
    ///
    /// `None` for any other form (a device, a volume by its number, a relative path), a server's
    /// pipes, a part that is empty, `.` or `..`, or holds a NUL, a `/` or a `:` (a stream of a
    /// file), a path with no file name, and one over [`MAX_PATH_UNITS`].
    pub(crate) fn from_shell(units: &[u16]) -> Option<WidePath> {
        let verbatim = strip_prefix(units, VERBATIM);
        let share = match verbatim {
            Some(rest) => strip_prefix(rest, VERBATIM_SHARE),
            None => strip_prefix(units, SHARE),
        };
        let (prefix, path) = match share {
            Some(path) => (&[VERBATIM, VERBATIM_SHARE][..], path),
            None => (&[VERBATIM][..], verbatim.unwrap_or(units)),
        };
        let is_file = match share {
            Some(path) => is_file_on_share(path),
            None => is_file_on_drive(path),
        };
        let len = prefix.iter().map(|part| part.len()).sum::<usize>() + path.len() + 1;
        if !is_file || len > MAX_PATH_UNITS {
            return None;
        }
        // The whole room at once: a buffer that grows frees its old block unwiped.
        let mut whole = Zeroizing::new(Vec::with_capacity(len));
        whole.extend(prefix.concat().into_iter().map(u16::from));
        whole.extend_from_slice(path);
        whole.push(0);
        Some(WidePath(whole))
    }

    /// The whole path with its final NUL, to open the file by.
    pub(crate) fn with_nul(&self) -> &[u16] {
        &self.0
    }

    /// The units after the last backslash.
    fn file_name(&self) -> &[u16] {
        let path = &self.0[..self.0.len() - 1];
        let start = path.iter().rposition(|unit| *unit == BACKSLASH);
        &path[start.map_or(0, |at| at + 1)..]
    }

    /// The file's name as text, with U+FFFD for each unpaired surrogate.
    pub(crate) fn display_name(&self) -> Zeroizing<String> {
        let shown = char::decode_utf16(self.file_name().iter().copied())
            .map(|read| read.unwrap_or(char::REPLACEMENT_CHARACTER));
        // The whole room at once, as above.
        let len = shown.clone().map(char::len_utf8).sum();
        let mut name = Zeroizing::new(String::with_capacity(len));
        name.extend(shown);
        name
    }

    /// The end of the file's name from its last dot, with it, as the system names its types;
    /// `None` for a name with no dot, or with nothing after it.
    pub(crate) fn extension(&self) -> Option<&[u16]> {
        let name = self.file_name();
        let dot = name.iter().rposition(|unit| *unit == DOT)?;
        Some(&name[dot..]).filter(|extension| extension.len() > 1)
    }
}

/// `units` after `prefix`, in either case of its letters.
fn strip_prefix<'a>(units: &'a [u16], prefix: &[u8]) -> Option<&'a [u16]> {
    let (start, rest) = units.split_at_checked(prefix.len())?;
    is_text(start, prefix).then_some(rest)
}

/// Whether `units` are the ASCII `text`, in either case of its letters.
fn is_text(units: &[u16], text: &[u8]) -> bool {
    units.len() == text.len()
        && units.iter().zip(text).all(|(unit, byte)| {
            u8::try_from(*unit).is_ok_and(|unit| unit.eq_ignore_ascii_case(byte))
        })
}

/// Whether `path` is `C:\` and a file below it.
fn is_file_on_drive(path: &[u16]) -> bool {
    let [letter, colon, BACKSLASH, below @ ..] = path else {
        return false;
    };
    let is_letter = u8::try_from(*letter).is_ok_and(|letter| letter.is_ascii_alphabetic());
    is_letter && *colon == u16::from(b':') && parts(below).all(is_plain)
}

/// Whether `path` is `server\share\` and a file below it.
fn is_file_on_share(path: &[u16]) -> bool {
    let share = parts(path).nth(1).unwrap_or_default();
    let holds_files = !NOT_FILE_SHARES.iter().any(|name| is_text(share, name));
    holds_files && parts(path).count() > 2 && parts(path).all(is_plain)
}

fn parts(path: &[u16]) -> impl Iterator<Item = &[u16]> {
    path.split(|unit| *unit == BACKSLASH)
}

/// Whether `part` is a plain name of a folder or a file. `?` alone is a server of the device
/// namespaces; no file system has such a name.
fn is_plain(part: &[u16]) -> bool {
    let is_special = [&b""[..], b".", b"..", b"?"]
        .iter()
        .any(|special| is_text(part, special));
    !is_special
        && !part
            .iter()
            .any(|unit| [0, u16::from(b'/'), u16::from(b':')].contains(unit))
}

impl fmt::Debug for WidePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WidePath")
            .field("len", &self.0.len())
            .finish()
    }
}

#[cfg(test)]
mod tests;
